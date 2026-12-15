//! The run report readers: a vitest JSON or `JUnit` XML report in, the model's `Run` rows
//! and diagnostics out. One call reads one report, which is one run. Both readers make
//! absolute paths root-relative (or say why they cannot), join each row to the `TestCase`
//! with its file and title path, and keep a row that joins nothing.

use std::collections::{HashMap, HashSet};

use serde::de::{self, DeserializeOwned, Unexpected};
use serde::{Deserialize, Deserializer};
use spirolo_model::{Diagnostic, JoinedCase, Run, RunOutcome, Severity, TestCase, TestKind};

/// What the binary knows about a run that its report does not say.
#[derive(Debug, Clone, Default)]
pub struct RunContext {
    /// Stable runner/configuration identity; only outcomes in one home are comparable.
    pub runner_home: Option<String>,
    /// In-tree, slash-separated path of the report; every row is tagged with it.
    pub report: String,
    /// Absolute path of the project root, which absolute paths in the report are made
    /// relative to.
    pub root: String,
    /// The run's id.
    pub run_id: String,
    /// Which attempt of the run the report records, from 0.
    pub attempt: u32,
    /// The label the run is ingested under, for example `idle` or `load`.
    pub condition: Option<String>,
    /// Hash of the tree the run was made on.
    pub tree_hash: Option<String>,
}

/// The rows and diagnostics one run report yields, rows sorted.
#[derive(Debug, Default)]
pub struct RunTables {
    /// One row per test the report names, plus one file-level row (empty title path,
    /// failed) per file that failed outside any test.
    pub runs: Vec<Run>,
    /// What the reader could not decide or wants the reader to know.
    pub diagnostics: Vec<Diagnostic>,
}

/// Read one vitest JSON report (the Jest-compatible `testResults[].assertionResults[]`
/// shape vitest 2.1 writes) into `Run` rows.
///
/// A file vitest marks `failed` with a message of its own failed outside any test: a hook
/// threw or the module did not load. It gets a file-level row (empty title path, failed),
/// and the tests vitest reports as skipped in it read as failed, since they never got to run.
/// A `beforeAll` inside a `describe` that throws leaves no message and no trace on the tests
/// it stopped, which vitest writes exactly as a test skipped on purpose: they read as skipped.
///
/// The bytes are never trusted to be well-formed: a report that is not JSON, whose top level
/// is not an object, or that has no `testResults` array yields a single
/// `run_report_unreadable` diagnostic and no rows.
/// Below that, each file result and each of its results is read on its own: one that does
/// not fit the schema is not recorded, with one `run_record_unreadable` warning naming its
/// index (and a result's file), and the rest is kept. A file result without the `status`
/// (`passed` or `failed`) or the `message` vitest writes on every file is one
/// `run_record_unreadable` warning naming it: its results are kept as written, with no
/// file-level row. A negative `duration` or `startTime`
/// is one `run_time_unreadable` warning: the row is kept with no duration, or every row with
/// no start, never 0.
#[must_use]
pub fn read_vitest_json(context: &RunContext, bytes: &[u8], test_cases: &[TestCase]) -> RunTables {
    let root: VitestRoot = match serde_json::from_slice(bytes) {
        Ok(root) => root,
        Err(error) => return unreadable(context, "vitest JSON", &error),
    };
    // A derived struct also reads from a JSON array, its fields in order: refuse one.
    if bytes.trim_ascii_start().first() != Some(&b'{') {
        return unreadable(
            context,
            "vitest JSON",
            &"its top level is an array, not an object",
        );
    }
    let mut runs = Vec::new();
    let mut diagnostics = Vec::new();
    let started_at_ms = vitest_start(context, root.start_time, &mut diagnostics);
    for (index, record) in root.test_results.iter().enumerate() {
        let file_result = match record {
            Record::Read(file_result) => file_result,
            Record::Unreadable(error) => {
                diagnostics.push(record_unreadable(
                    context,
                    &format!(
                        "file result {index} is not readable and its results are not recorded: \
                         {error}"
                    ),
                ));
                continue;
            }
        };
        let Some(file) = relative(&context.root, &file_result.name) else {
            diagnostics.push(outside_root(
                context,
                &file_result.name,
                file_result.assertion_results.len(),
            ));
            continue;
        };
        if let Some(unread) = file_result.unread() {
            let message = format!("file result {index} ({file}) {unread}");
            diagnostics.push(record_unreadable(context, &message));
        }
        let failed_outside_tests = file_result.failed_outside_tests();
        if failed_outside_tests {
            // The file itself failed: one row with an empty title path records it, so a
            // file that failed at load, and so has no results, still leaves a trace.
            runs.push(Run {
                file: file.clone(),
                title: String::new(),
                run_id: context.run_id.clone(),
                attempt: context.attempt,
                title_path: Vec::new(),
                outcome: RunOutcome::Failed,
                duration_ms: None,
                retries: None,
                tree_hash: context.tree_hash.clone(),
                started_at_ms,
                condition: context.condition.clone(),
                report: context.report.clone(),
                runner_home: context.runner_home.clone(),
                joined: None,
            });
        }
        for (index, record) in file_result.assertion_results.iter().enumerate() {
            let result = match record {
                Record::Read(result) => result,
                Record::Unreadable(error) => {
                    diagnostics.push(record_unreadable(
                        context,
                        &format!(
                            "result {index} of {file} is not readable and is not recorded: {error}"
                        ),
                    ));
                    continue;
                }
            };
            let mut outcome = vitest_outcome(result);
            if failed_outside_tests && outcome == RunOutcome::Skipped {
                outcome = RunOutcome::Failed;
            }
            let mut title_path = result.ancestor_titles.clone();
            title_path.push(result.title.clone());
            let title = title_path.join(" > ");
            runs.push(Run {
                duration_ms: vitest_duration(context, result, &file, &title, &mut diagnostics),
                file: file.clone(),
                title,
                run_id: context.run_id.clone(),
                attempt: context.attempt,
                outcome,
                retries: vitest_retries(result),
                tree_hash: context.tree_hash.clone(),
                started_at_ms,
                condition: context.condition.clone(),
                report: context.report.clone(),
                runner_home: context.runner_home.clone(),
                joined: join_case(&file, &title_path, test_cases),
                title_path,
            });
        }
    }
    runs.sort();
    RunTables { runs, diagnostics }
}

/// The report's `startTime`, in milliseconds since the Unix epoch, as whole ones. No value is
/// no start; a negative one is no start either and one `run_time_unreadable` warning.
fn vitest_start(
    context: &RunContext,
    start_time: Option<f64>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<u64> {
    let ms = start_time?;
    readable_time(whole_ms(ms), context, diagnostics, || {
        format!(
            "the report's startTime {ms} is not a time in milliseconds since the Unix epoch; its \
             rows are kept with no start"
        )
    })
}

/// A result's `duration`, in milliseconds, as whole ones. A result vitest gives no
/// duration (left out or `null`) has none; a negative one is none either and one
/// `run_time_unreadable` warning.
fn vitest_duration(
    context: &RunContext,
    result: &AssertionResult,
    file: &str,
    title: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<u64> {
    let ms = result.duration?;
    readable_time(whole_ms(ms), context, diagnostics, || {
        format!(
            "test {title:?} in {file} has duration {ms}, which is not a duration in \
             milliseconds; its row is kept with no duration"
        )
    })
}

/// Read one `JUnit` XML report (`testsuite`/`testcase`, as vitest 2.1's `junit` reporter
/// writes it) into `Run` rows.
///
/// `classname` names the file and `name` the title path, its
/// parts separated by `" > "`; a `failure` or `error` child means failed, a `skipped`
/// child means skipped, and a retry child (`flakyFailure`, `rerunFailure` and their
/// `Error` twins) with no final failure means passed on retry.
/// Vitest 4's synthetic failed testcase named after the file/suite becomes a file-level
/// row with an empty title path; skipped sibling tests read as failed, as in the JSON reader.
/// A `describe` whose `beforeAll` threw is a failed testcase named with its own title only;
/// the tests under it read as failed when every one is skipped, since an `afterAll` that
/// threw after its tests ran leaves the same case.
///
/// A `time` that is not a number, or is NaN, infinite or negative, is one
/// `run_time_unreadable` warning, and the row is kept with no duration, never 0. A suite
/// `timestamp` whose date or time of day does not exist is one such warning too, and is not
/// read as the run's start; one in a shape the reader does not place is not read either,
/// with no warning.
#[must_use]
pub fn read_junit_xml(context: &RunContext, bytes: &[u8], test_cases: &[TestCase]) -> RunTables {
    let text = String::from_utf8_lossy(bytes);
    let document = match roxmltree::Document::parse(&text) {
        Ok(document) => document,
        Err(error) => return unreadable(context, "JUnit XML", &error),
    };
    let mut diagnostics = Vec::new();
    let started_at_ms = document
        .descendants()
        .filter(|node| node.has_tag_name("testsuite"))
        .filter_map(|suite| {
            let stamp = suite.attribute("timestamp")?;
            match utc_ms(stamp) {
                Timestamp::At(ms) => Some(ms),
                Timestamp::NotRead => None,
                Timestamp::DoesNotExist => readable_time(None, context, &mut diagnostics, || {
                    format!(
                        "suite {:?} has timestamp {stamp:?}, which is not a date and time that \
                         exist; it is not read as the run's start",
                        suite.attribute("name").unwrap_or_default()
                    )
                }),
            }
        })
        .min();
    let failed_suites: HashSet<_> = document
        .descendants()
        .filter(|case| case.has_tag_name("testcase") && junit_file_failure(*case))
        .filter_map(|case| case.parent())
        .map(|suite| suite.id())
        .collect();
    let stopped_describes = junit_stopped_describes(&document);
    let mut runs = Vec::new();
    for case in document
        .descendants()
        .filter(|node| node.has_tag_name("testcase"))
    {
        let Some(classname) = case.attribute("classname") else {
            diagnostics.push(Diagnostic {
                code: "run_report_testcase_without_file".to_owned(),
                severity: Severity::Warning,
                file: Some(context.report.clone()),
                span: None,
                message: format!(
                    "{} has a testcase {:?} with no classname; it is not recorded",
                    context.report,
                    case.attribute("name").unwrap_or_default()
                ),
            });
            continue;
        };
        let Some(file) = relative(&context.root, classname) else {
            diagnostics.push(outside_root(context, classname, 1));
            continue;
        };
        let file_failure = junit_file_failure(case);
        let mut outcome = junit_outcome(case);
        if outcome == RunOutcome::Skipped
            && case.parent().is_some_and(|suite| {
                failed_suites.contains(&suite.id())
                    || describe_paths(case.attribute("name").unwrap_or_default())
                        .any(|describe| stopped_describes.contains(&(suite.id(), describe)))
            })
        {
            outcome = RunOutcome::Failed;
        }
        let title_path: Vec<String> = if file_failure {
            Vec::new()
        } else {
            case.attribute("name")
                .unwrap_or_default()
                .split(" > ")
                .map(str::to_owned)
                .collect()
        };
        runs.push(Run {
            title: title_path.join(" > "),
            run_id: context.run_id.clone(),
            attempt: context.attempt,
            outcome,
            duration_ms: junit_duration(context, case, &file, &mut diagnostics),
            retries: junit_retries(case),
            tree_hash: context.tree_hash.clone(),
            started_at_ms,
            condition: context.condition.clone(),
            report: context.report.clone(),
            runner_home: context.runner_home.clone(),
            joined: if file_failure {
                None
            } else {
                join_case(&file, &title_path, test_cases)
            },
            title_path,
            file,
        });
    }
    runs.sort();
    RunTables { runs, diagnostics }
}

/// A `testcase`'s `time`, in seconds, as whole milliseconds. A case with no `time` has no
/// duration; one whose `time` is not a number, or is NaN, infinite or negative, has none
/// either and is one `run_time_unreadable` warning.
fn junit_duration(
    context: &RunContext,
    case: roxmltree::Node<'_, '_>,
    file: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<u64> {
    let time = case.attribute("time")?;
    let ms = time
        .parse::<f64>()
        .ok()
        .and_then(|seconds| whole_ms(seconds * 1000.0));
    readable_time(ms, context, diagnostics, || {
        format!(
            "test {:?} in {file} has time {time:?}, which is not a duration in seconds; its row \
             is kept with no duration",
            case.attribute("name").unwrap_or_default()
        )
    })
}

/// The describes, by suite and title path, whose `beforeAll` threw and so stopped their
/// tests. Vitest's `junit` reporter writes such a hook as one failed testcase named with the
/// describe's own title only (no `" > "`), after the tests, which it reports as skipped. It
/// writes the same case for an `afterAll` that threw once the tests had run, so a describe
/// counts only when every test under it is skipped.
fn junit_stopped_describes<'a>(
    document: &'a roxmltree::Document<'_>,
) -> HashSet<(roxmltree::NodeId, &'a str)> {
    let cases = || {
        document
            .descendants()
            .filter(|node| node.has_tag_name("testcase"))
            .filter_map(|case| Some((case, case.parent()?.id(), case.attribute("name")?)))
    };
    let failed_titles: HashSet<_> = cases()
        .filter(|(case, _, _)| junit_outcome(*case) == RunOutcome::Failed)
        .map(|(_, suite, name)| (suite, name))
        .collect();
    let mut all_skipped = HashMap::new();
    for (case, suite, name) in cases() {
        let skipped = junit_outcome(case) == RunOutcome::Skipped;
        for describe in describe_paths(name) {
            let title = describe.rsplit(" > ").next().unwrap_or(describe);
            if failed_titles.contains(&(suite, title)) {
                *all_skipped.entry((suite, describe)).or_insert(true) &= skipped;
            }
        }
    }
    all_skipped
        .into_iter()
        .filter_map(|(describe, skipped)| skipped.then_some(describe))
        .collect()
}

/// The describe paths a testcase `name` lies under: each of its prefixes that ends before a
/// `" > "`, outermost first.
fn describe_paths(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices(" > ").map(|(end, _)| &name[..end])
}

/// Vitest 4 records a failure outside tests as a synthetic testcase named after its file
/// and suite. It is a file failure, not a test whose title happens to be a path.
fn junit_file_failure(case: roxmltree::Node<'_, '_>) -> bool {
    let Some(file) = case.attribute("classname") else {
        return false;
    };
    case.attribute("name") == Some(file)
        && case.parent().is_some_and(|suite| {
            suite.has_tag_name("testsuite") && suite.attribute("name") == Some(file)
        })
        && junit_outcome(case) == RunOutcome::Failed
}

/// The children a `JUnit` writer (Maven Surefire's shape) records for an attempt that
/// failed before a rerun: without a final `failure` or `error`, the case passed on a retry.
const RETRY_CHILDREN: [&str; 4] = ["flakyFailure", "flakyError", "rerunFailure", "rerunError"];

/// How many of a `testcase`'s children carry one of `tags`.
fn children_count(case: roxmltree::Node<'_, '_>, tags: &[&str]) -> u32 {
    let n = case
        .children()
        .filter(|child| tags.iter().any(|tag| child.has_tag_name(*tag)))
        .count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A `testcase`'s outcome from its children.
fn junit_outcome(case: roxmltree::Node<'_, '_>) -> RunOutcome {
    if children_count(case, &["failure", "error"]) > 0 {
        RunOutcome::Failed
    } else if children_count(case, &["skipped"]) > 0 {
        RunOutcome::Skipped
    } else if children_count(case, &RETRY_CHILDREN) > 0 {
        RunOutcome::PassedOnRetry
    } else {
        RunOutcome::Passed
    }
}

/// Retries a `testcase` took. Vitest writes one `failure` per failed attempt, so a failed
/// case took one retry less than its failures, plus any retry children; a pass on retry
/// took one per retry child; a plain pass shows none; a skip never ran.
fn junit_retries(case: roxmltree::Node<'_, '_>) -> Option<u32> {
    let retried = children_count(case, &RETRY_CHILDREN);
    match junit_outcome(case) {
        RunOutcome::Failed => Some(
            children_count(case, &["failure", "error"])
                .saturating_sub(1)
                .saturating_add(retried),
        ),
        RunOutcome::Skipped => None,
        RunOutcome::Passed | RunOutcome::PassedOnRetry => Some(retried),
    }
}

/// What a suite's `timestamp` says about when the run started.
enum Timestamp {
    /// Milliseconds since the Unix epoch.
    At(u64),
    /// A value the reader chooses not to read, not a wrong one: a shape it does not place
    /// (no zone, an offset, another layout), or an instant before the epoch or past what
    /// `u64` milliseconds hold.
    NotRead,
    /// The shape the reader places, naming a date or a time of day that does not exist.
    DoesNotExist,
}

/// A UTC timestamp as `JUnit` writers stamp a suite, `YYYY-MM-DDTHH:MM:SS[.fff]Z`. A
/// timestamp with no `Z` names no zone, so it is not read.
fn utc_ms(stamp: &str) -> Timestamp {
    let Some(parts) = UtcParts::parse(stamp) else {
        return Timestamp::NotRead;
    };
    if !parts.exists() {
        return Timestamp::DoesNotExist;
    }
    let UtcParts {
        year,
        month,
        day,
        hour,
        minute,
        second,
        millis,
    } = parts;
    // In i128, where no year an i64 holds overflows; a time past u64 milliseconds is not read.
    let seconds = days_from_civil(year.into(), month.into(), day.into()) * 86_400
        + i128::from(hour * 3600 + minute * 60 + second);
    u64::try_from(seconds * 1000 + i128::from(millis)).map_or(Timestamp::NotRead, Timestamp::At)
}

/// The fields of a timestamp in the shape [`utc_ms`] reads, as written.
struct UtcParts {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    millis: i64,
}

impl UtcParts {
    /// The fields of `stamp`, when it has the shape [`utc_ms`] reads; nothing here checks
    /// that they name a real instant.
    fn parse(stamp: &str) -> Option<Self> {
        let stamp = stamp.strip_suffix('Z')?;
        let (date, time) = stamp.split_once('T')?;
        let mut date = date.splitn(3, '-').map(str::parse::<i64>);
        let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
        let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
        let mut clock = clock.splitn(3, ':').map(str::parse::<i64>);
        let (hour, minute, second) = (
            clock.next()?.ok()?,
            clock.next()?.ok()?,
            clock.next()?.ok()?,
        );
        let millis = if fraction.is_empty() {
            0
        } else {
            format!("{fraction:0<3}").get(..3)?.parse::<i64>().ok()?
        };
        Some(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            millis,
        })
    }

    /// Whether the date and the time of day exist: a month from 1 to 12, a day within the
    /// month's length, an hour up to 23, a minute and a second up to 59.
    fn exists(&self) -> bool {
        (1..=12).contains(&self.month)
            && (1..=days_in_month(self.year, self.month)).contains(&self.day)
            && (0..24).contains(&self.hour)
            && (0..60).contains(&self.minute)
            && (0..60).contains(&self.second)
    }
}

/// The number of days in `month` (1 to 12) of a proleptic Gregorian `year`.
const fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's `days_from_civil`).
const fn days_from_civil(year: i128, month: i128, day: i128) -> i128 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The whole result for a report the reader cannot parse: one diagnostic, no rows.
fn unreadable(context: &RunContext, format: &str, error: &dyn std::fmt::Display) -> RunTables {
    let path = &context.report;
    RunTables {
        runs: Vec::new(),
        diagnostics: vec![Diagnostic {
            code: "run_report_unreadable".to_owned(),
            severity: Severity::Error,
            file: Some(path.clone()),
            span: None,
            message: format!("{path} is not a readable {format} report: {error}"),
        }],
    }
}

/// A result's outcome. Vitest keeps the messages of failed attempts on a result that
/// passed on retry, so a `passed` result with any message passed only on retry.
fn vitest_outcome(result: &AssertionResult) -> RunOutcome {
    match result.status.as_str() {
        "passed" if result.failure_messages.is_empty() => RunOutcome::Passed,
        "passed" => RunOutcome::PassedOnRetry,
        "failed" => RunOutcome::Failed,
        _ => RunOutcome::Skipped,
    }
}

/// Join a row to the model's `TestCase` with the same file and the same title path: its
/// `describe` titles, then its own title, compared part by part. Only kind-test cases with
/// a literal title are candidates; a row the model cannot see stays unjoined, not guessed.
///
/// `test_cases` is sorted by file, as the model keeps its `TestCase` table, so the file's
/// cases are found by binary search: a ledger of thousands of runs joins in one pass over its
/// rows, not one pass over every test per row.
pub(crate) fn join_case(
    file: &str,
    title_path: &[String],
    test_cases: &[TestCase],
) -> Option<JoinedCase> {
    let start = test_cases.partition_point(|case| case.file.as_str() < file);
    let end = start + test_cases[start..].partition_point(|case| case.file == file);
    test_cases[start..end]
        .iter()
        .filter(|case| case.kind == TestKind::Test)
        .find(|case| {
            case.title.as_ref().is_some_and(|title| {
                title_path.split_last().is_some_and(|(last, suites)| {
                    last == title && suites == case.suite_path.as_slice()
                })
            })
        })
        .map(|case| JoinedCase {
            file: case.file.clone(),
            span: case.span,
        })
}

/// Retries a result took. Vitest keeps one message per failed attempt: a pass after `n`
/// messages took `n` retries, a fail after `n` messages took `n - 1`. A skipped result
/// never ran, so it has none to count.
fn vitest_retries(result: &AssertionResult) -> Option<u32> {
    let messages = u32::try_from(result.failure_messages.len()).unwrap_or(u32::MAX);
    match result.status.as_str() {
        "passed" => Some(messages),
        "failed" => Some(messages.saturating_sub(1)),
        _ => None,
    }
}

/// Milliseconds as a report writes them (a float) to whole milliseconds, rounded; `None`
/// for a value that is no span of time: NaN, an infinity or a negative number.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole_ms(ms: f64) -> Option<u64> {
    (ms.is_finite() && ms >= 0.0).then(|| ms.round() as u64)
}

/// A time value of the report as it reads; when it does not (`None`), one
/// `run_time_unreadable` warning, whose `message` names the test (or suite) and the value as
/// written and says what the row keeps instead.
fn readable_time(
    ms: Option<u64>,
    context: &RunContext,
    diagnostics: &mut Vec<Diagnostic>,
    message: impl FnOnce() -> String,
) -> Option<u64> {
    if ms.is_none() {
        diagnostics.push(Diagnostic {
            code: "run_time_unreadable".to_owned(),
            severity: Severity::Warning,
            file: Some(context.report.clone()),
            span: None,
            message: format!("{}: {}", context.report, message()),
        });
    }
    ms
}

/// The warning for a record of the report that does not fit the schema and is not
/// recorded; `message` names the record by its index, and its file when it has one.
fn record_unreadable(context: &RunContext, message: &str) -> Diagnostic {
    Diagnostic {
        code: "run_record_unreadable".to_owned(),
        severity: Severity::Warning,
        file: Some(context.report.clone()),
        span: None,
        message: format!("{}: {message}", context.report),
    }
}

/// A report's file path as a root-relative one. A relative path is taken as relative to
/// the root already; an absolute one must lie under `root`, or it has no in-tree name.
fn relative(root: &str, path: &str) -> Option<String> {
    if !path.starts_with('/') {
        return Some(path.to_owned());
    }
    path.strip_prefix(root.trim_end_matches('/'))
        .and_then(|rest| rest.strip_prefix('/'))
        .map(str::to_owned)
}

/// The diagnostic for a report file whose absolute path is not under the root: its
/// `results` rows are dropped rather than attributed to a guessed path.
fn outside_root(context: &RunContext, path: &str, results: usize) -> Diagnostic {
    Diagnostic {
        code: "run_report_path_outside_root".to_owned(),
        severity: Severity::Warning,
        file: Some(context.report.clone()),
        span: None,
        message: format!(
            "{} names {path}, which is not under {}; its {results} results are not recorded",
            context.report, context.root
        ),
    }
}

/// One record of the report read on its own: the schema's type when the record fits it,
/// otherwise the error. Only the record being read is held as a JSON value, so one that does
/// not fit is skipped alone. A record is an object: an array does not fit, though a derived
/// struct would read its items as the fields in order.
#[derive(Debug)]
enum Record<T> {
    Read(T),
    Unreadable(serde_json::Error),
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Record<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let record = serde_json::Value::deserialize(deserializer)?;
        if record.is_array() {
            return Ok(Self::Unreadable(de::Error::invalid_type(
                Unexpected::Seq,
                &"an object",
            )));
        }
        Ok(T::deserialize(record).map_or_else(Self::Unreadable, Self::Read))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VitestRoot {
    #[serde(default)]
    start_time: Option<f64>,
    test_results: Vec<Record<FileResult>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileResult {
    name: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    message: Option<String>,
    assertion_results: Vec<Record<AssertionResult>>,
}

impl FileResult {
    /// What the file result lacks of the shape vitest writes on every file (a `status` of
    /// `passed` or `failed`, and a `message`) and what the reader does then; `None` when it
    /// has both.
    fn unread(&self) -> Option<String> {
        let mut unread = Vec::new();
        match self.status.as_deref() {
            Some("passed" | "failed") => {}
            Some(status) => unread.push(format!(
                "has the status `{status}`, neither `passed` nor `failed`"
            )),
            None => unread.push("has no `status`".to_owned()),
        }
        if self.message.is_none() {
            unread.push("has no `message`".to_owned());
        }
        (!unread.is_empty()).then(|| {
            format!(
                "{}: it gets no file-level row, and its results are recorded as written",
                unread.join(", and ")
            )
        })
    }

    /// Whether the file failed outside any test body: vitest marks the file `failed` and
    /// gives it its own message when a hook threw or the module failed to load. A file that
    /// failed only through its tests carries an empty message.
    fn failed_outside_tests(&self) -> bool {
        self.status.as_deref() == Some("failed")
            && self
                .message
                .as_deref()
                .is_some_and(|message| !message.is_empty())
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssertionResult {
    #[serde(default)]
    ancestor_titles: Vec<String>,
    title: String,
    status: String,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    failure_messages: Vec<String>,
}
