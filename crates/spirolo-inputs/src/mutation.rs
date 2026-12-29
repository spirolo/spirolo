//! The mutation report reader: a Stryker `mutation.json` (the mutation-testing-elements
//! schema) in, the model's three mutation row kinds and diagnostics out.

use std::collections::{BTreeMap, BTreeSet};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use spirolo_model::{
    Bail, Diagnostic, JoinedCase, MutantStatus, Mutants, MutationReport, MutationTest, Severity,
    Span, TestCase, TestKind,
};

/// The rows and diagnostics one mutation report yields. The binary merges the tables of
/// several reports and sorts them; a single call fills one [`MutationReport`] row.
#[derive(Debug, Default, Serialize)]
pub struct MutationTables {
    /// One row per mutant the report describes.
    pub mutants: Vec<Mutants>,
    /// One row per test the report names.
    pub tests: Vec<MutationTest>,
    /// The report's own provenance row, unless the bytes did not parse.
    pub reports: Vec<MutationReport>,
    /// What the reader could not decide or wants the reader to know.
    pub diagnostics: Vec<Diagnostic>,
}

/// Read one mutation report from its bytes into the model's rows.
///
/// Every row is tagged with `path` (the report's in-tree, slash-separated location).
/// `test_cases` are the model's tests, used to join each named test to the row it
/// describes; pass an empty slice when no join is wanted. The bytes are never trusted to be
/// well-formed: a report that is not JSON or has no `files` object yields a single
/// `mutation_report_unreadable` diagnostic and no rows. Below that, each file block, mutant
/// and test definition is read on its own: one that does not fit the schema is skipped with
/// one `mutation_record_unreadable` warning naming its file key, and its index and id when
/// it has them, and the rest is kept. A mutant whose location is past its line, past the
/// source, or ends before it starts is kept with one `mutation_location_out_of_range`
/// warning naming its file key and id. Per-test data and bail are read from the rows kept.
/// The ids `killedBy` names and no kept test carries are one `mutation_test_undefined`
/// warning, in a report that has per-test data.
#[must_use]
pub fn read_mutation_report(path: &str, bytes: &[u8], test_cases: &[TestCase]) -> MutationTables {
    let root: Root = match serde_json::from_slice(bytes) {
        Ok(root) => root,
        Err(error) => {
            return MutationTables {
                diagnostics: vec![Diagnostic {
                    code: "mutation_report_unreadable".to_owned(),
                    severity: Severity::Error,
                    file: Some(path.to_owned()),
                    span: None,
                    message: format!("{path} is not a readable mutation report: {error}"),
                }],
                ..MutationTables::default()
            };
        }
    };

    let package = package_dir(path, root.config.as_ref());
    let mut diagnostics = Vec::new();
    let mutants = read_mutants(path, &package, root.files, &mut diagnostics);
    let tests = read_tests(
        path,
        &package,
        root.test_files,
        test_cases,
        &mut diagnostics,
    );

    let per_test_data = !tests.is_empty();
    let bail = bail_of(root.config.as_ref(), &mutants);

    if per_test_data {
        diagnostics.extend(undefined_killers(path, &mutants, &tests));
    } else {
        diagnostics.push(Diagnostic {
            code: "mutation_report_no_per_test".to_owned(),
            severity: Severity::Warning,
            file: Some(path.to_owned()),
            span: None,
            message: format!("{path} carries no per-test data; redundant-test cannot use it"),
        });
    }
    if matches!(bail, Bail::Declared | Bail::Inferred) {
        let how = if bail == Bail::Inferred {
            "appears to have been"
        } else {
            "was"
        };
        diagnostics.push(Diagnostic {
            code: "mutation_report_bailed".to_owned(),
            severity: Severity::Warning,
            file: Some(path.to_owned()),
            span: None,
            message: format!(
                "{path} {how} produced with bail; re-run with disableBail so every killing test is recorded"
            ),
        });
    }

    let report = MutationReport {
        path: path.to_owned(),
        schema_version: root.schema_version.clone(),
        tool: root.framework.as_ref().and_then(|f| f.name.clone()),
        tool_version: root.framework.as_ref().and_then(|f| f.version.clone()),
        per_test_data,
        bail,
    };

    MutationTables {
        mutants,
        tests,
        reports: vec![report],
        diagnostics,
    }
}

/// The mutant rows of the report's `files`, keyed in-tree under `package`. A file block or
/// a mutant that does not fit the schema is skipped with one warning in `diagnostics`.
fn read_mutants(
    path: &str,
    package: &str,
    files: BTreeMap<String, Record<FileResult>>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<Mutants> {
    let mut mutants = Vec::new();
    for (file, block) in files {
        let result = match block {
            Record::Read(result) => result,
            Record::Unreadable { error, .. } => {
                diagnostics.push(record_unreadable(
                    path,
                    &format!("file `{file}` is not readable and its mutants were skipped: {error}"),
                ));
                continue;
            }
        };
        let source = result.source.as_deref();
        for (index, record) in result.mutants.into_iter().enumerate() {
            let mutant = match record {
                Record::Read(mutant) => mutant,
                Record::Unreadable { id, error } => {
                    diagnostics.push(record_unreadable(
                        path,
                        &format!(
                            "mutant {index}{} of file `{file}` is not readable and was skipped: \
                             {error}",
                            id_of(id.as_deref()),
                        ),
                    ));
                    continue;
                }
            };
            let mut reasons = Vec::new();
            let span = mutant.location.to_span(source, &mut reasons);
            if !reasons.is_empty() {
                diagnostics.push(location_out_of_range(path, &file, &mutant.id, &reasons));
            }
            mutants.push(Mutants {
                file: format!("{package}{file}"),
                span,
                id: mutant.id,
                mutator: mutant.mutator_name,
                status: status_of(&mutant.status),
                killed_by: sorted(&mutant.killed_by),
                covered_by: sorted(&mutant.covered_by),
                report: path.to_owned(),
            });
        }
    }
    mutants
}

/// The test rows of the report's `testFiles`, keyed in-tree under `package` and joined to
/// `test_cases`. A test file block or a test that does not fit the schema is skipped with
/// one warning in `diagnostics`.
fn read_tests(
    path: &str,
    package: &str,
    test_files: BTreeMap<String, Record<TestFile>>,
    test_cases: &[TestCase],
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<MutationTest> {
    let mut tests = Vec::new();
    for (key, block) in test_files {
        let test_file = match block {
            Record::Read(test_file) => test_file,
            Record::Unreadable { error, .. } => {
                diagnostics.push(record_unreadable(
                    path,
                    &format!(
                        "test file `{key}` is not readable and its tests were skipped: {error}"
                    ),
                ));
                continue;
            }
        };
        let file = format!("{package}{key}");
        for (index, record) in test_file.tests.into_iter().enumerate() {
            let test = match record {
                Record::Read(test) => test,
                Record::Unreadable { id, error } => {
                    diagnostics.push(record_unreadable(
                        path,
                        &format!(
                            "test {index}{} of test file `{key}` is not readable and was \
                             skipped: {error}",
                            id_of(id.as_deref()),
                        ),
                    ));
                    continue;
                }
            };
            tests.push(MutationTest {
                report: path.to_owned(),
                joined: join_case(&file, &test.name, test_cases),
                id: test.id,
                name: test.name,
                file: file.clone(),
            });
        }
    }
    tests
}

/// The warning for a record of the report that does not fit the schema and was skipped;
/// `message` names the record by its file key, and its index and id when it has them.
fn record_unreadable(path: &str, message: &str) -> Diagnostic {
    Diagnostic {
        code: "mutation_record_unreadable".to_owned(),
        severity: Severity::Warning,
        file: Some(path.to_owned()),
        span: None,
        message: format!("{path}: {message}"),
    }
}

/// The warning for a mutant whose location does not fit its file's source or ends before
/// it starts; the row is kept, and `reasons` say what is out of range.
fn location_out_of_range(path: &str, file: &str, id: &str, reasons: &[String]) -> Diagnostic {
    Diagnostic {
        code: "mutation_location_out_of_range".to_owned(),
        severity: Severity::Warning,
        file: Some(path.to_owned()),
        span: None,
        message: format!(
            "{path}: the location of mutant `{id}` of file `{file}` is out of range: {}",
            reasons.join("; ")
        ),
    }
}

/// The warning for the ids `killedBy` names and no test row carries, each named once, or
/// `None` when there is no such id.
fn undefined_killers(
    path: &str,
    mutants: &[Mutants],
    tests: &[MutationTest],
) -> Option<Diagnostic> {
    let defined: BTreeSet<&str> = tests.iter().map(|test| test.id.as_str()).collect();
    let undefined: BTreeSet<&str> = mutants
        .iter()
        .flat_map(|mutant| &mutant.killed_by)
        .map(String::as_str)
        .filter(|id| !defined.contains(id))
        .collect();
    if undefined.is_empty() {
        return None;
    }
    let ids: Vec<String> = undefined.iter().map(|id| format!("`{id}`")).collect();
    Some(Diagnostic {
        code: "mutation_test_undefined".to_owned(),
        severity: Severity::Warning,
        file: Some(path.to_owned()),
        span: None,
        message: format!(
            "{path}: redundant-test leaves out the test ids `killedBy` names and no readable \
             test definition carries: {}",
            ids.join(", ")
        ),
    })
}

/// ` (id `…`)` when a record that does not fit the schema still carries a string `id`, so
/// the warning names it the way the report does; empty otherwise.
fn id_of(id: Option<&str>) -> String {
    id.map_or_else(String::new, |id| format!(" (id `{id}`)"))
}

/// Where Stryker writes its JSON report, relative to the package it ran in, unless the
/// config's `jsonReporter.fileName` says otherwise.
const DEFAULT_REPORT_FILE: &str = "reports/mutation/mutation.json";

/// The in-tree directory of the package the report was produced in, with a trailing `/`
/// (empty at the tree root). Stryker keys `files` and `testFiles` relative to the directory
/// it ran in and writes the report at `jsonReporter.fileName` under it, so the package is
/// the report's path with that file name taken off its end.
fn package_dir(path: &str, config: Option<&serde_json::Value>) -> String {
    let file_name = config
        .and_then(|c| c.get("jsonReporter"))
        .and_then(|r| r.get("fileName"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or(DEFAULT_REPORT_FILE);
    let file_name = file_name.trim_start_matches("./");
    path.strip_suffix(file_name)
        .filter(|dir| dir.is_empty() || dir.ends_with('/'))
        .unwrap_or("")
        .to_owned()
}

/// Decide whether the report's kill sets are whole or truncated by bail.
///
/// The config's `disableBail` is believed when the report carries it. Absent it, bail is
/// inferred from the shape the truncation leaves: every killed mutant naming exactly one
/// killer while at least one mutant is covered by more than one test.
fn bail_of(config: Option<&serde_json::Value>, mutants: &[Mutants]) -> Bail {
    if let Some(disable_bail) = config
        .and_then(|c| c.get("disableBail"))
        .and_then(serde_json::Value::as_bool)
    {
        return if disable_bail {
            Bail::Disabled
        } else {
            Bail::Declared
        };
    }

    let killed: Vec<&Mutants> = mutants
        .iter()
        .filter(|m| m.status == MutantStatus::Killed)
        .collect();
    if killed.is_empty() {
        return Bail::Unknown;
    }
    let every_killed_has_one_killer = killed.iter().all(|m| m.killed_by.len() == 1);
    let some_covered_by_many = mutants.iter().any(|m| m.covered_by.len() > 1);
    if every_killed_has_one_killer && some_covered_by_many {
        Bail::Inferred
    } else {
        Bail::Unknown
    }
}

/// Join a report's test to the model's `TestCase` that names it: same file, and the
/// case's `describe` titles and own title, read as one sequence of whitespace-separated
/// words, equal to the report's `name` read the same way. Stryker's runners name a test by
/// its suite titles and title joined with single spaces. Only kind-test rows are
/// candidates; a name the model does not carry stays unjoined rather than guessed.
fn join_case(file: &str, name: &str, test_cases: &[TestCase]) -> Option<JoinedCase> {
    let words: Vec<&str> = name.split_whitespace().collect();
    test_cases
        .iter()
        .filter(|case| case.kind == TestKind::Test && case.file == file)
        .find(|case| full_name_words(case).is_some_and(|case_words| case_words == words))
        .map(|case| JoinedCase {
            file: case.file.clone(),
            span: case.span,
        })
}

/// A `TestCase`'s full name as words: its `describe` titles, then its own title, each split
/// on whitespace. `None` when the title is not a literal, so it never matches.
fn full_name_words(case: &TestCase) -> Option<Vec<&str>> {
    let title = case.title.as_ref()?;
    Some(
        case.suite_path
            .iter()
            .chain(std::iter::once(title))
            .flat_map(|part| part.split_whitespace())
            .collect(),
    )
}

/// Sort and deduplicate a list of test ids so a row is byte-stable across runs.
fn sorted(ids: &[String]) -> Vec<String> {
    let mut ids = ids.to_vec();
    ids.sort();
    ids.dedup();
    ids
}

/// Map a Stryker status string to the model's enum; an unknown status is treated as
/// `Pending` (recognised, nothing measured) rather than dropped.
fn status_of(status: &str) -> MutantStatus {
    match status {
        "Killed" => MutantStatus::Killed,
        "Survived" => MutantStatus::Survived,
        "NoCoverage" => MutantStatus::NoCoverage,
        "Timeout" => MutantStatus::Timeout,
        "RuntimeError" => MutantStatus::RuntimeError,
        "CompileError" => MutantStatus::CompileError,
        "Ignored" => MutantStatus::Ignored,
        _ => MutantStatus::Pending,
    }
}

// ------------------------------------------------------------- the schema

/// One record of the report read on its own: the schema's type when the record fits it,
/// otherwise the error and the record's `id` when it carries a string one. Only the record
/// being read is held as a JSON value, never the whole report, so one that does not fit is
/// skipped alone.
#[derive(Debug)]
enum Record<T> {
    Read(T),
    Unreadable {
        id: Option<String>,
        error: serde_json::Error,
    },
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Record<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let record = serde_json::Value::deserialize(deserializer)?;
        let id = record
            .get("id")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        Ok(match T::deserialize(record) {
            Ok(read) => Self::Read(read),
            Err(error) => Self::Unreadable { id, error },
        })
    }
}

/// The top of a mutation-testing-elements report; only the fields the reader reads.
#[derive(Debug, Deserialize)]
struct Root {
    #[serde(rename = "schemaVersion")]
    schema_version: Option<String>,
    files: BTreeMap<String, Record<FileResult>>,
    #[serde(default, rename = "testFiles")]
    test_files: BTreeMap<String, Record<TestFile>>,
    framework: Option<Framework>,
    config: Option<serde_json::Value>,
}

/// The tool that wrote the report; Stryker fills this with its own name and version.
#[derive(Debug, Deserialize)]
struct Framework {
    name: Option<String>,
    version: Option<String>,
}

/// One test file's block, naming the tests the report's ids reference.
#[derive(Debug, Deserialize)]
struct TestFile {
    tests: Vec<Record<TestDefinition>>,
}

/// One test the report names.
#[derive(Debug, Deserialize)]
struct TestDefinition {
    id: String,
    name: String,
}

/// One mutated file's result block.
#[derive(Debug, Deserialize)]
struct FileResult {
    source: Option<String>,
    mutants: Vec<Record<MutantResult>>,
}

/// One mutant.
#[derive(Debug, Deserialize)]
struct MutantResult {
    id: String,
    #[serde(rename = "mutatorName")]
    mutator_name: Option<String>,
    location: Location,
    status: String,
    #[serde(default, rename = "killedBy")]
    killed_by: Vec<String>,
    #[serde(default, rename = "coveredBy")]
    covered_by: Vec<String>,
}

/// A mutant's source range, in the schema's one-based line/column pairs.
#[derive(Debug, Deserialize)]
struct Location {
    start: Position,
    end: Position,
}

impl Location {
    /// Resolve the range to a byte [`Span`] against the file's source, so mutants sort by
    /// position the way every other table does. A source the report omits leaves the byte
    /// offsets at zero but keeps the line and column. An end outside the source, or an end
    /// before the start, adds one line to `reasons` and the span is still returned.
    fn to_span(&self, source: Option<&str>, reasons: &mut Vec<String>) -> Span {
        let (start, end) = source.map_or((0, 0), |source| {
            (
                self.start.offset("start", source, reasons),
                self.end.offset("end", source, reasons),
            )
        });
        if (self.end.line, self.end.column) < (self.start.line, self.start.column) {
            reasons.push(format!(
                "end {}:{} comes before start {}:{}",
                self.end.line, self.end.column, self.start.line, self.start.column
            ));
        }
        Span {
            start,
            end,
            line: self.start.line,
            column: self.start.column,
        }
    }
}

/// A one-based line/column pair.
#[derive(Debug, Deserialize)]
struct Position {
    line: u32,
    column: u32,
}

impl Position {
    /// The byte offset of this one-based line/column in `source`. A column past the end of
    /// its line (the line ending not counted) is placed at the end of that line, and a line
    /// the source does not have at the end of the source; either adds a line to `reasons`,
    /// naming the position as `which` end of the range.
    fn offset(&self, which: &str, source: &str, reasons: &mut Vec<String>) -> u32 {
        let target = self.line as usize;
        let column = self.column.saturating_sub(1) as usize;
        let mut offset = 0usize;
        for (index, line) in source.split_inclusive('\n').enumerate() {
            if index + 1 == target {
                let text = line.strip_suffix('\n').unwrap_or(line);
                let text = text.strip_suffix('\r').unwrap_or(text);
                if column > text.len() {
                    reasons.push(format!(
                        "{which} {}:{} is past the end of line {}",
                        self.line, self.column, self.line
                    ));
                }
                offset += column.min(text.len());
                return u32::try_from(offset).unwrap_or(u32::MAX);
            }
            offset += line.len();
        }
        reasons.push(format!(
            "{which} {}:{} is outside the source, lines 1 to {}",
            self.line,
            self.column,
            source.split_inclusive('\n').count()
        ));
        u32::try_from(source.len()).unwrap_or(u32::MAX)
    }
}
