//! The text views print what the analysed project wrote, so a test title holding control
//! characters must reach the reader's terminal as visible escapes: no raw ESC to recolour
//! it, no U+202E to reorder it, no tab or newline to split an agent row. The JSON keeps the
//! title as it is, since serde escapes it there.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use assert_cmd::Command;

#[path = "support/policy.rs"]
mod policy_support;

fn spirolo() -> Command {
    Command::cargo_bin("spirolo").unwrap()
}

/// The title the fixture's first test carries once JavaScript has read its escapes
/// (`node -e` prints the same string for the literal below).
const TITLE: &str = "a\u{1b}[31mred\tx\ny\u{202e}z";

/// A fresh project under the target tree holding `files` (path, contents).
fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    policy_support::info(&root);
    for (path, contents) in files {
        std::fs::write(root.join(path), contents).unwrap();
    }
    root
}

/// A project whose first test is titled [`TITLE`] and whose second, with the same body, is
/// titled `plain title`: the same rows for both, so the two can be compared line for line.
fn project(name: &str) -> PathBuf {
    fixture(
        name,
        &[(
            "src/widget.test.ts",
            "import { describe, it, expect } from 'vitest'\n\
             describe('widget', () => {\n\
             \x20 it('a\\x1b[31mred\\tx\\ny\\u202ez', () => { expect(1).toBeTruthy() })\n\
             \x20 it('plain title', () => { expect(1).toBeTruthy() })\n\
             })\n",
        )],
    )
}

/// A test file path holding ESC, a tab and U+202E. Windows refuses control characters in
/// file names, so the tests that write it run on Unix only.
#[cfg(unix)]
const PATH: &str = "src/p\u{1b}[31m\t\u{202e}q.test.ts";

/// [`PATH`] as the text views print it.
#[cfg(unix)]
const PATH_SHOWN: &str = "src/p\\u{1b}[31m\\u{9}\\u{202e}q.test.ts";

/// A project whose one test file is [`PATH`] and holds two weak tests, so the diagnostics
/// and findings that quote its path carry the control characters.
#[cfg(unix)]
fn path_project(name: &str) -> PathBuf {
    fixture(
        name,
        &[(
            PATH,
            "import { it, expect } from 'vitest'\n\
             it('one', () => { expect(1).toBeTruthy() })\n\
             it('two', () => { expect(2).toBeDefined() })\n",
        )],
    )
}

fn stdout(args: &[&str], root: &Path) -> String {
    let output = spirolo().args(args).arg(root).output().unwrap();
    String::from_utf8(output.stdout).unwrap()
}

/// No raw ESC and no U+202E anywhere in `out`, and the title's ESC shown as `\u{1b}`.
fn assert_escaped(out: &str) {
    assert!(!out.contains('\u{1b}'), "raw ESC in:\n{out}");
    assert!(!out.contains('\u{202e}'), "raw U+202E in:\n{out}");
    assert!(
        out.contains("a\\u{1b}[31mred"),
        "no visible escape in:\n{out}"
    );
}

#[test]
fn list_prints_control_characters_in_a_title_as_visible_escapes() {
    let root = project("terminal-list");
    assert_escaped(&stdout(&["list"], &root));
}

#[test]
fn list_agent_keeps_a_title_with_control_characters_on_one_row() {
    let root = project("terminal-list-agent");
    let out = stdout(&["list", "--agent"], &root);
    assert_escaped(&out);
    let fields = |needle: &str| {
        let rows: Vec<&str> = out
            .lines()
            .filter(|line| line.starts_with("test_cases\t") && line.contains(needle))
            .collect();
        assert_eq!(rows.len(), 1, "{needle} rows in:\n{out}");
        rows[0].split('\t').count()
    };
    assert_eq!(fields("a\\u{1b}[31mred"), fields("plain title"));
    // Every row of the view still names its table: no title spilled onto a line of its own.
    let tables = [
        "modules",
        "test_cases",
        "pairings",
        "handlers",
        "gates",
        "diagnostic",
    ];
    for line in out.lines() {
        assert!(
            tables.contains(&line.split('\t').next().unwrap()),
            "stray line {line:?} in:\n{out}"
        );
    }
}

#[test]
#[cfg(unix)]
fn list_prints_control_characters_in_a_diagnostic_as_visible_escapes() {
    let root = path_project("terminal-list-diagnostic");
    let out = stdout(&["list"], &root);
    assert!(!out.contains('\u{1b}'), "raw ESC in:\n{out}");
    assert!(
        out.contains(&format!(
            "no source module paired with test file {PATH_SHOWN}"
        )),
        "no escaped diagnostic in:\n{out}"
    );
}

#[test]
#[cfg(unix)]
fn list_agent_keeps_a_diagnostic_with_control_characters_on_one_row() {
    let root = path_project("terminal-list-agent-diagnostic");
    let out = stdout(&["list", "--agent"], &root);
    assert!(!out.contains('\u{1b}'), "raw ESC in:\n{out}");
    let rows: Vec<Vec<&str>> = out
        .lines()
        .filter(|line| line.starts_with("diagnostic\t"))
        .map(|line| line.split('\t').collect())
        .collect();
    assert_eq!(rows.len(), 1, "{out}");
    // diagnostic, severity, code, file, message: the tab in the path is no sixth field.
    assert_eq!(rows[0].len(), 5, "{out}");
    assert_eq!(rows[0][3], PATH_SHOWN);
}

#[test]
fn check_prints_control_characters_in_a_title_as_visible_escapes() {
    let root = project("terminal-check");
    assert_escaped(&stdout(&["check", "--all"], &root));
}

#[test]
#[cfg(unix)]
fn check_prints_control_characters_in_a_path_as_visible_escapes() {
    let root = path_project("terminal-check-path");
    let out = stdout(&["check", "--all"], &root);
    assert!(!out.contains('\u{1b}'), "raw ESC in:\n{out}");
    assert!(
        out.contains(&format!("  {PATH_SHOWN} (2)\n")),
        "no escaped file group in:\n{out}"
    );
}

/// Every line of a `check --agent` view: a finding row of five fields (rule, status,
/// severity, location, message) or an `explain` or `proposal` row of three under it.
fn assert_agent_rows(out: &str) {
    for line in out.lines() {
        let fields = line.split('\t').count();
        let sub_row = line.starts_with("\texplain\t") || line.starts_with("\tproposal\t");
        assert_eq!(
            fields,
            if sub_row { 3 } else { 5 },
            "malformed row {line:?} in:\n{out}"
        );
    }
}

#[test]
fn check_agent_keeps_a_title_with_control_characters_on_one_row() {
    let root = project("terminal-check-agent");
    let out = stdout(&["check", "--all", "--agent"], &root);
    assert_escaped(&out);
    assert_agent_rows(&out);
    let rows = |needle: &str| {
        out.lines()
            .filter(|line| line.starts_with("weak-assertion\t") && line.contains(needle))
            .map(|line| line.split('\t').count())
            .collect::<Vec<_>>()
    };
    assert_eq!(rows("a\\u{1b}[31mred"), rows("\"plain title\""));
    assert_eq!(rows("\"plain title\"").len(), 1, "{out}");
}

#[test]
#[cfg(unix)]
fn check_agent_keeps_a_path_with_control_characters_in_one_field() {
    let root = path_project("terminal-check-agent-path");
    let out = stdout(&["check", "--all", "--agent"], &root);
    assert!(!out.contains('\u{1b}'), "raw ESC in:\n{out}");
    assert_agent_rows(&out);
    assert!(
        out.contains(&format!("\t{PATH_SHOWN}:2\t")),
        "no escaped location in:\n{out}"
    );
}

#[test]
#[cfg(unix)]
fn check_prints_a_single_row_location_and_a_duplicate_partner_as_visible_escapes() {
    // One weak test in each of two files, with the same body: each file's row stands alone
    // under its location, and duplicate-test names the other file as the partner.
    let body = "import { it, expect } from 'vitest'\nit('one', () => { expect(1).toBeTruthy() })\n";
    let root = fixture(
        "terminal-check-single",
        &[("src/a.test.ts", body), (PATH, body)],
    );
    let out = stdout(&["check", "--all"], &root);
    assert!(!out.contains('\u{1b}'), "raw ESC in:\n{out}");
    assert!(
        out.contains(&format!("  {PATH_SHOWN}:2 test \"one\"")),
        "no escaped location in:\n{out}"
    );
    assert!(
        out.contains(&format!(", at {PATH_SHOWN}:2")),
        "no escaped partner in:\n{out}"
    );
}

#[test]
fn check_json_keeps_the_title_as_the_project_wrote_it() {
    let root = project("terminal-check-json");
    let json: serde_json::Value =
        serde_json::from_str(&stdout(&["check", "--all", "--format", "json"], &root)).unwrap();
    let titles: Vec<&str> = json["test_cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|case| case["title"].as_str())
        .collect();
    assert!(titles.contains(&TITLE), "{titles:?}");
    let duplicate = json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["rule"] == "duplicate-test")
        .unwrap();
    assert!(
        duplicate["message"].as_str().unwrap().contains(TITLE),
        "{duplicate}"
    );
}
