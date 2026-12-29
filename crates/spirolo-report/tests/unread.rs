//! The agent rows for files a run could not read. The module row and both diagnostics are
//! what `spirolo list --format json` gives for a Jest test written with Flow.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use spirolo_model::Model;

fn model(diagnostics: serde_json::Value) -> Model {
    Model {
        modules: serde_json::from_value(serde_json::json!([{
            "constants": [], "exports": [], "imports": [], "language": "javascript",
            "mocks": [], "parse_status": "failed", "path": "src/__tests__/add-test.js",
        }]))
        .unwrap(),
        diagnostics: serde_json::from_value(diagnostics).unwrap(),
        ..Model::default()
    }
}

fn unpaired() -> serde_json::Value {
    serde_json::json!({
        "code": "unpaired_test", "file": "src/__tests__/add-test.js", "severity": "warning",
        "message": "no source module paired with test file src/__tests__/add-test.js",
        "span": null,
    })
}

fn parse_failed() -> serde_json::Value {
    serde_json::json!({
        "code": "parse_failed", "file": "src/__tests__/add-test.js", "severity": "error",
        "message": "Flow is not supported",
        "span": { "column": 1, "end": 16, "line": 1, "start": 0 },
    })
}

#[test]
fn the_reason_given_for_an_unread_file_is_its_error_whatever_else_is_said_about_it() {
    // A warning about the same file, listed first, is not why the file was not read.
    let model = model(serde_json::json!([unpaired(), parse_failed()]));
    assert_eq!(
        spirolo_report::render_check_agent(&model, &[]),
        "diagnostic\terror\tparse_failed\tsrc/__tests__/add-test.js\tFlow is not supported\n"
    );
}

#[test]
fn an_unread_file_the_model_gives_no_reason_for_still_has_its_agent_row() {
    let model = model(serde_json::json!([]));
    assert_eq!(
        spirolo_report::render_check_agent(&model, &[]),
        "diagnostic\terror\tparse_failed\tsrc/__tests__/add-test.js\tthe file could not be read\n"
    );
}

#[test]
fn a_reason_that_quotes_a_control_character_stays_on_one_row() {
    // The parser quotes the character it stopped on: here an escape and a file separator.
    // Each is written as a visible escape, so the row keeps its five fields on one line.
    let mut failed = parse_failed();
    failed["message"] = "Invalid Character `\u{1b}[31m` `\u{1c}`".into();
    let model = model(serde_json::json!([failed]));
    assert_eq!(
        spirolo_report::render_check_agent(&model, &[]),
        "diagnostic\terror\tparse_failed\tsrc/__tests__/add-test.js\tInvalid Character `\\u{1b}[31m` `\\u{1c}`\n"
    );
}

/// A file the project named with an escape that clears the screen, a tab, a newline that
/// starts a fake warning line, and a right-to-left override.
const HOSTILE: &str = "src/a\u{1b}[2J\t\n! 0 of 9 files could not be read\u{202e}.js";
const HOSTILE_ESCAPED: &str =
    "src/a\\u{1b}[2J\\u{9}\\u{a}! 0 of 9 files could not be read\\u{202e}.js";

/// The parser's message for that file, quoting an escape and U+009B, the one-character
/// control sequence introducer.
const HOSTILE_REASON: &str = "Invalid Character `\u{1b}[2J` `\u{9b}31m`";
const HOSTILE_REASON_ESCAPED: &str = "Invalid Character `\\u{1b}[2J` `\\u{9b}31m`";

fn hostile_model() -> Model {
    let mut failed = parse_failed();
    failed["file"] = HOSTILE.into();
    failed["message"] = HOSTILE_REASON.into();
    Model {
        modules: serde_json::from_value(serde_json::json!([{
            "constants": [], "exports": [], "imports": [], "language": "javascript",
            "mocks": [], "parse_status": "failed", "path": HOSTILE,
        }]))
        .unwrap(),
        diagnostics: serde_json::from_value(serde_json::json!([failed])).unwrap(),
        ..Model::default()
    }
}

#[test]
fn an_unread_path_with_control_characters_stays_in_its_field() {
    assert_eq!(
        spirolo_report::render_check_agent(&hostile_model(), &[]),
        format!("diagnostic\terror\tparse_failed\t{HOSTILE_ESCAPED}\t{HOSTILE_REASON_ESCAPED}\n")
    );
}

#[test]
fn the_unread_warning_prints_a_path_with_control_characters_as_visible_escapes() {
    let human =
        spirolo_report::render_check_human(&hostile_model(), std::time::Duration::ZERO, &[], &[]);
    assert!(!human.contains('\u{1b}'), "raw ESC in:\n{human}");
    assert!(!human.contains('\u{202e}'), "raw U+202E in:\n{human}");
    assert!(!human.contains('\u{9b}'), "raw U+009B in:\n{human}");
    assert!(
        human.contains(&format!("  {HOSTILE_ESCAPED}:1 {HOSTILE_REASON_ESCAPED}\n")),
        "no escaped path in:\n{human}"
    );
    assert_eq!(
        human.matches("files could not be read").count(),
        2,
        "the real warning and the escaped name only:\n{human}"
    );
}

#[test]
fn an_unread_path_the_model_gives_no_reason_for_stays_in_its_field() {
    let mut model = hostile_model();
    model.diagnostics.clear();
    assert_eq!(
        spirolo_report::render_check_agent(&model, &[]),
        format!("diagnostic\terror\tparse_failed\t{HOSTILE_ESCAPED}\tthe file could not be read\n")
    );
}

#[test]
fn every_bidirectional_control_in_an_unread_path_is_escaped_and_other_text_is_kept() {
    // The nine controls that reorder text, then accents and an arrow, which print as they are.
    let path =
        "src/\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}café→.js";
    let model = Model {
        modules: serde_json::from_value(serde_json::json!([{
            "constants": [], "exports": [], "imports": [], "language": "javascript",
            "mocks": [], "parse_status": "failed", "path": path,
        }]))
        .unwrap(),
        ..Model::default()
    };
    assert_eq!(
        spirolo_report::render_check_agent(&model, &[]),
        "diagnostic\terror\tparse_failed\tsrc/\\u{202a}\\u{202b}\\u{202c}\\u{202d}\\u{202e}\
         \\u{2066}\\u{2067}\\u{2068}\\u{2069}café→.js\tthe file could not be read\n"
    );
}

#[test]
fn a_unicode_line_separator_in_an_unread_path_or_reason_stays_in_its_row() {
    // U+2028 and U+2029 end a line for Python's `str.splitlines()` and JavaScript's `/m`.
    let mut failed = parse_failed();
    failed["file"] = "src/b\u{2028}fake\u{2029}row.test.js".into();
    failed["message"] = "Invalid Character `\u{2028}`".into();
    let model = Model {
        modules: serde_json::from_value(serde_json::json!([{
            "constants": [], "exports": [], "imports": [], "language": "javascript",
            "mocks": [], "parse_status": "failed", "path": "src/b\u{2028}fake\u{2029}row.test.js",
        }]))
        .unwrap(),
        diagnostics: serde_json::from_value(serde_json::json!([failed])).unwrap(),
        ..Model::default()
    };
    assert_eq!(
        spirolo_report::render_check_agent(&model, &[]),
        "diagnostic\terror\tparse_failed\tsrc/b\\u{2028}fake\\u{2029}row.test.js\t\
         Invalid Character `\\u{2028}`\n"
    );
}

#[test]
fn the_markdown_view_keeps_a_hostile_path_and_reason_inside_their_cells() {
    // The path holds a newline that would end the table row, and both hold an escape.
    let mut model = hostile_model();
    let report = spirolo_report::render_check_markdown(&model, &[]);
    assert!(!report.contains('\u{1b}'), "raw ESC in:\n{report}");
    let row = report.lines().find(|line| line.starts_with("| src/a"));
    assert_eq!(
        row,
        Some(
            "| src/a&#92;u{1b}&#91;2J&#92;u{9}&#92;u{a}! 0 of 9 files could not be read\
             &#92;u{202e}.js:1 | Invalid Character &#96;&#92;u{1b}&#91;2J&#96; \
             &#96;&#92;u{9b}31m&#96; |"
        ),
        "{report}"
    );

    // A file the model gives no reason for still has its row.
    model.diagnostics.clear();
    let report = spirolo_report::render_check_markdown(&model, &[]);
    assert!(
        report.contains(".js | the file could not be read |\n"),
        "{report}"
    );
}
