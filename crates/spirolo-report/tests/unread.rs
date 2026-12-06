//! The agent rows for files a run could not read. The module row and both diagnostics are
//! what `spirolo list --format json` gives for a Jest test written with Flow.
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
    // The parser quotes the character it stopped on: here an escape, a file separator and a
    // line separator. None of them reaches the row.
    let mut failed = parse_failed();
    failed["message"] = "Invalid Character `\u{1b}[31m` `\u{1c}` `\u{2028}`".into();
    let model = model(serde_json::json!([failed]));
    assert_eq!(
        spirolo_report::render_check_agent(&model, &[]),
        "diagnostic\terror\tparse_failed\tsrc/__tests__/add-test.js\tInvalid Character `[31m` `` ``\n"
    );
}
