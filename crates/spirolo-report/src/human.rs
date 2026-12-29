//! The two text views over the model: one for a person, one for an agent.
//!
//! Both are views over the same rows the JSON carries. The only thing the human view
//! knows that the JSON does not is how long the run took.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::time::Duration;

use serde::Serialize;
use spirolo_model::{Diagnostic, Model, ParseStatus, Severity, TestKind};

use crate::terminal::escape_controls;

/// The one line `spirolo list` opens with: what the model saw, and how long it took.
///
/// The timing lives here and nowhere else — putting it in the JSON would make two runs
/// over the same tree differ.
pub fn summary_line(model: &Model, elapsed: Duration) -> String {
    let tests = model
        .test_cases
        .iter()
        .filter(|case| case.kind == TestKind::Test)
        .count();
    format!(
        "{} files · {} test files · {tests} tests{} · {} expects · {} handlers · {} configs · {}",
        model.modules.len(),
        model.test_files.len(),
        framework_breakdown(model),
        model.assertion_count(),
        model.handlers.len(),
        model.gates.len(),
        format_elapsed(elapsed),
    )
}

/// The per-framework test counts, as ` (97 vitest, 12 playwright)`, so a suite that
/// mixes runners reads each apart. Empty when there are no tests, so an empty project's
/// summary stays `0 tests`. Frameworks are listed in name order for a stable line.
fn framework_breakdown(model: &Model) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for case in &model.test_cases {
        if case.kind == TestKind::Test {
            *counts
                .entry(case.framework.as_deref().unwrap_or("unknown"))
                .or_default() += 1;
        }
    }
    if counts.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = counts
        .iter()
        .map(|(framework, count)| format!("{count} {framework}"))
        .collect();
    format!(" ({})", parts.join(", "))
}

/// The default view: the summary line, then one section per non-empty table, then the
/// diagnostics. Always ends with a newline.
pub fn render_human(model: &Model, elapsed: Duration) -> String {
    let mut out = summary_line(model, elapsed);
    out.push('\n');

    for (name, rows) in sections(model) {
        if rows.is_empty() {
            continue;
        }
        let _ = write!(out, "\n{name}\n");
        for row in rows {
            let _ = writeln!(out, "  {}", escaped(&row).join("  "));
        }
    }

    let diagnostics = render_diagnostics(model, "  ");
    if !diagnostics.is_empty() {
        let _ = write!(out, "\ndiagnostics\n{diagnostics}");
    }

    out
}

/// The `--agent` view: tables and diagnostics and nothing else.
///
/// Tab-separated, one row per line, first field naming the table. No summary, no
/// headings, no alignment, nothing to parse around. An empty model renders as the
/// empty string.
pub fn render_agent(model: &Model) -> String {
    let mut out = String::new();

    for (name, rows) in sections(model) {
        for row in rows {
            let _ = writeln!(out, "{name}\t{}", escaped(&row).join("\t"));
        }
    }

    for diagnostic in &model.diagnostics {
        let _ = writeln!(out, "diagnostic\t{}", agent_diagnostic(diagnostic));
    }

    out
}

/// A row's cells as the text views print them ([`escape_controls`]).
fn escaped(row: &[String]) -> Vec<Cow<'_, str>> {
    row.iter().map(|cell| escape_controls(cell)).collect()
}

/// Every table as (name, rows of already-stringified cells), in a fixed order.
fn sections(model: &Model) -> Vec<(&'static str, Vec<Vec<String>>)> {
    vec![
        (
            "modules",
            model
                .modules
                .iter()
                .map(|module| {
                    vec![
                        module.path.clone(),
                        token(&module.language),
                        format!("{} imports", module.imports.len()),
                        format!("{} exports", module.exports.len()),
                    ]
                })
                .collect(),
        ),
        (
            "test_cases",
            model
                .test_cases
                .iter()
                .map(|case| {
                    vec![
                        format!("{}:{}", case.file, case.span.line),
                        token(&case.kind),
                        case.title.clone().unwrap_or_else(|| "<dynamic>".to_owned()),
                        format!("{} expects", case.assertions.len()),
                    ]
                })
                .collect(),
        ),
        (
            "pairings",
            model
                .pairings
                .iter()
                .map(|pairing| {
                    vec![
                        pairing.test_file.clone(),
                        pairing.source_module.clone(),
                        token(&pairing.reason),
                    ]
                })
                .collect(),
        ),
        (
            "handlers",
            model
                .handlers
                .iter()
                .map(|handler| {
                    vec![
                        format!("{}:{}", handler.file, handler.span.line),
                        handler.method.clone().unwrap_or_else(|| "ANY".to_owned()),
                        handler
                            .pattern
                            .clone()
                            .unwrap_or_else(|| "<opaque>".to_owned()),
                    ]
                })
                .collect(),
        ),
        (
            "gates",
            model
                .gates
                .iter()
                .map(|gate| vec![gate.source.clone(), token(&gate.tool)])
                .collect(),
        ),
    ]
}

fn render_diagnostics(model: &Model, indent: &str) -> String {
    let mut out = String::new();
    for diagnostic in &model.diagnostics {
        let where_ = diagnostic.file.as_deref().map_or_else(String::new, |file| {
            diagnostic.span.map_or_else(
                || format!("{file} "),
                |span| format!("{file}:{} ", span.line),
            )
        });
        let _ = writeln!(
            out,
            "{indent}{} {}{} [{}]",
            token(&diagnostic.severity),
            escape_controls(&where_),
            escape_controls(&diagnostic.message),
            diagnostic.code
        );
    }
    out
}

fn agent_diagnostic(diagnostic: &Diagnostic) -> String {
    format!(
        "{}\t{}\t{}\t{}",
        token(&diagnostic.severity),
        diagnostic.code,
        escape_controls(diagnostic.file.as_deref().unwrap_or("-")),
        escape_controls(&diagnostic.message),
    )
}

/// The one spelling of an enum value, taken from the JSON schema so the text views and
/// the JSON never teach an agent two different vocabularies for the same thing.
fn token<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// Milliseconds under a second, one decimal of seconds above it.
fn format_elapsed(elapsed: Duration) -> String {
    if elapsed.as_secs() == 0 {
        format!("{}ms", elapsed.as_millis())
    } else {
        format!("{:.1}s", elapsed.as_secs_f64())
    }
}

/// How many files the unread-files warning, human or markdown, names before it counts the rest.
const UNREAD_SHOWN: usize = 3;

/// The codes that say a file was not read, for the files that have no `Module` row, whose
/// diagnostic is all the model says of them: a data file (`package.json`, `jest.config.json`)
/// that was opened and could not be parsed, a CI workflow that could not be read, and a file
/// whose path is not UTF-8.
const UNREAD_FILE_CODES: [&str; 5] = [
    "manifest_invalid",
    "parse_failed",
    "nesting_too_deep",
    PATH_NOT_UTF8_CODE,
    "unreadable_file",
];

/// The one of [`UNREAD_FILE_CODES`] whose file never has a `Module` row. Its path is an escaped
/// spelling, which another file can have as its name.
const PATH_NOT_UTF8_CODE: &str = "path_not_utf8";

/// The code of a directory the run could not read: the files in it are not known.
const UNREAD_DIRECTORY_CODE: &str = "unreadable_directory";

/// One input the run could not read, a file or a directory: the path as the model spells it,
/// and the diagnostic that says why when the model has one.
type UnreadInput<'a> = (&'a str, Option<&'a Diagnostic>);

/// Whether the input is a directory: it is counted apart, since what it holds is not known.
fn is_directory((_, why): &UnreadInput<'_>) -> bool {
    why.is_some_and(|diagnostic| diagnostic.code == UNREAD_DIRECTORY_CODE)
}

/// Everything the run could not read at all, in path order: every module the model holds as
/// [`ParseStatus::Failed`] (not parsed, in a language Spirolo does not read, or never
/// reaching the parser) with the file's first error, or without an error its first
/// diagnostic; every file without a row that a diagnostic says was not read
/// ([`UNREAD_FILE_CODES`]); and every directory ([`UNREAD_DIRECTORY_CODE`]). No rule saw
/// anything in them, so a run that lists some has not checked the whole project.
fn unread_inputs(model: &Model) -> Vec<UnreadInput<'_>> {
    let mut why: BTreeMap<&str, &Diagnostic> = BTreeMap::new();
    for diagnostic in &model.diagnostics {
        let Some(file) = diagnostic.file.as_deref() else {
            continue;
        };
        let known = why.get(file).map(|known| known.severity);
        if known.is_none()
            || (known != Some(Severity::Error) && diagnostic.severity == Severity::Error)
        {
            why.insert(file, diagnostic);
        }
    }
    let modules: BTreeSet<&str> = model.modules.iter().map(|m| m.path.as_str()).collect();
    let mut unread: Vec<UnreadInput<'_>> = model
        .modules
        .iter()
        .filter(|module| module.parse_status == ParseStatus::Failed)
        .map(|module| {
            let path = module.path.as_str();
            (path, why.get(path).copied())
        })
        .collect();
    unread.extend(model.diagnostics.iter().filter_map(|diagnostic| {
        let path = diagnostic.file.as_deref()?;
        let input = (path, Some(diagnostic));
        let file = UNREAD_FILE_CODES.contains(&diagnostic.code.as_str());
        let has_row = diagnostic.code != PATH_NOT_UTF8_CODE && modules.contains(path);
        (is_directory(&input) || (file && !has_row)).then_some(input)
    }));
    unread.sort_by_key(|(path, _)| *path);
    unread
}

/// What the human and markdown reports say about what the run could not read, so that
/// both say the same.
pub(crate) struct Unread<'a> {
    /// Why the run has no health grade, or `None` when it has one: files were not read and
    /// the others hold no test. The tests decide, not the test files: a helper under
    /// `__tests__` counts as a test file and holds none, and an unread test no runner config
    /// claims is not known as a test file. A test file was read all the same when only a
    /// `package.json` that was not could say whether it runs.
    pub(crate) not_graded: Option<&'static str>,
    /// What the grade covers: `3 of 5 files`, and the directories it leaves out.
    pub(crate) read: String,
    /// The sentence that opens the warning: how many of how many files, and how many
    /// directories.
    pub(crate) count: String,
    /// The first [`UNREAD_SHOWN`] of [`unread_inputs`].
    pub(crate) named: Vec<UnreadInput<'a>>,
    /// The count of the inputs past the named ones, when there are some.
    pub(crate) rest: Option<String>,
    /// One diagnostic for each of [`unread_inputs`], the named ones and the rest.
    pub(crate) diagnostics: Vec<Diagnostic>,
}

/// The [`Unread`] of a run, `None` when everything was read.
pub(crate) fn unread(model: &Model) -> Option<Unread<'_>> {
    let mut named = unread_inputs(model);
    if named.is_empty() {
        return None;
    }
    let diagnostics = unread_diagnostics(&named);
    let directories = named.iter().filter(|input| is_directory(input)).count();
    let unread = named.len() - directories;
    let read = model
        .modules
        .iter()
        .filter(|module| module.parse_status != ParseStatus::Failed)
        .count();
    // A file without a `Module` row joins the total only because it is one of the unread.
    let files = read + unread;
    let of_files = format!("{unread} of {files} files");
    let of_directories = match directories {
        1 => "1 directory".to_owned(),
        count => format!("{count} directories"),
    };
    let (covers, what) = match (unread, directories) {
        (_, 0) => (format!("{read} of {files} files"), of_files),
        (0, _) => (
            format!("{read} files, {of_directories} not read"),
            of_directories,
        ),
        _ => (
            format!("{read} of {files} files, {of_directories} not read"),
            format!("{of_files} and {of_directories}"),
        ),
    };
    let them = if (unread, directories) == (0, 1) {
        "it"
    } else {
        "them"
    };
    let read_a_test = model
        .test_cases
        .iter()
        .any(|case| case.kind == TestKind::Test);
    let undecided_test = model
        .uncollected
        .iter()
        .any(|file| file.unread_manifest.is_some());
    let more = named.split_off(named.len().min(UNREAD_SHOWN));
    let kind = match (more.len(), more.iter().any(is_directory)) {
        (1, false) => " file",
        (_, false) => " files",
        (_, true) => "",
    };
    Some(Unread {
        not_graded: (!read_a_test).then_some(if undecided_test {
            "the package.json above a test file could not be read, so whether that test runs is \
             not known"
        } else {
            "no test found in the files that were read"
        }),
        read: covers,
        count: format!("{what} could not be read: nothing in {them} was checked"),
        named,
        rest: (!more.is_empty())
            .then(|| format!("and {} more{kind} (spirolo list shows them)", more.len())),
        diagnostics,
    })
}

/// The warnings a check-family human report prints under its health line, about input the run
/// went without: what it could not read, then a module resolution that could not load.
pub(crate) fn write_input_warnings(out: &mut String, model: &Model) {
    if let Some(unread) = unread(model) {
        let _ = write!(out, "{unread}");
    }
    write_resolution_warning(out, model);
}

/// The warning a check-family human report prints under its health line, and `impact` after its
/// lists: how many files or directories could not be read, then the first [`UNREAD_SHOWN`] with
/// the line and the reason (the reason alone when it opens with the path), then a count of the
/// rest.
impl std::fmt::Display for Unread<'_> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(out, "! {}", self.count)?;
        for (path, why) in &self.named {
            let line = why
                .and_then(|diagnostic| diagnostic.span)
                .map_or_else(String::new, |span| format!(":{}", span.line));
            // A reason that opens with the path (a file above the size limit, a file nested too
            // deep) already names the file: the row is the reason alone, not the path twice. The
            // reason of a directory never does, though one named `the` looks like it.
            let may_name_itself = !is_directory(&(*path, *why));
            match why {
                Some(diagnostic) if may_name_itself && diagnostic.message.starts_with(path) => {
                    writeln!(out, "  {}", escape_controls(&diagnostic.message))?;
                }
                _ => {
                    let reason = why.map_or_else(String::new, |diagnostic| {
                        format!(" {}", escape_controls(&diagnostic.message))
                    });
                    writeln!(out, "  {}{line}{reason}", escape_controls(path))?;
                }
            }
        }
        if let Some(rest) = &self.rest {
            writeln!(out, "  {rest}")?;
        }
        Ok(())
    }
}

/// One diagnostic for each input the run could not read ([`unread_inputs`]), in path order. A
/// file the model gives no reason for gets a `parse_failed` error that says only that.
fn unread_diagnostics(unread: &[UnreadInput<'_>]) -> Vec<Diagnostic> {
    unread
        .iter()
        .map(|(path, why)| {
            why.cloned().unwrap_or_else(|| Diagnostic {
                code: "parse_failed".to_owned(),
                severity: Severity::Error,
                file: Some((*path).to_owned()),
                span: None,
                message: "the file could not be read".to_owned(),
            })
        })
        .collect()
}

/// The agent rows for what the run could not read: one `diagnostic` row a file or directory,
/// in the shape `spirolo list --agent` gives a diagnostic, however many there are. A file the
/// model gives no reason for is an `error` `parse_failed` row that says only that. Empty
/// when everything was read.
#[must_use]
pub(crate) fn agent_unread_rows(model: &Model) -> String {
    let mut out = String::new();
    for diagnostic in unread_diagnostics(&unread_inputs(model)) {
        let _ = writeln!(out, "diagnostic\t{}", agent_diagnostic(&diagnostic));
    }
    out
}

/// How many `tsconfig_unloadable` lines the resolution warning lists before it counts the rest.
const UNLOADABLE_SHOWN: usize = 3;

/// The warning a check-family human report prints under its health line when the run's
/// module resolution could not load for the project (a `module_resolution_failed` warning):
/// a banner, the configs that failed, then the cause and the fix one clause a line. Nothing
/// when resolution loaded, or when only nested configs failed ([`is_resolution_note`]).
fn write_resolution_warning(out: &mut String, model: &Model) {
    let Some(failure) = model
        .diagnostics
        .iter()
        .find(|d| d.code == "module_resolution_failed" && d.severity == Severity::Warning)
    else {
        return;
    };
    let _ = writeln!(
        out,
        "! module resolution failed: the rows that depend on it are marked unreliable"
    );
    let unloadable: Vec<&Diagnostic> = model
        .diagnostics
        .iter()
        .filter(|d| d.code == "tsconfig_unloadable")
        .collect();
    for diagnostic in unloadable.iter().take(UNLOADABLE_SHOWN) {
        let _ = writeln!(out, "  {}", escape_controls(&diagnostic.message));
    }
    if unloadable.len() > UNLOADABLE_SHOWN {
        let _ = writeln!(
            out,
            "  and {} more tsconfigs (spirolo list shows them)",
            unloadable.len() - UNLOADABLE_SHOWN
        );
    }
    // The message's clauses (what was left unresolved, the cause, the fix, what is marked)
    // are `; `-separated; one line each reads louder than one long line.
    for clause in escape_controls(&failure.message).split("; ") {
        let _ = writeln!(out, "  {clause}");
    }
}

/// Whether `diagnostic` is a module-resolution failure confined to nested configs of an
/// installed project: an `info`, printed as one closing ` note` line rather than a warning.
pub(crate) fn is_resolution_note(diagnostic: &Diagnostic) -> bool {
    diagnostic.code == "module_resolution_failed" && diagnostic.severity == Severity::Info
}
