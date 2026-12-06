//! The text views print what the analysed project wrote, so a test title holding control
//! characters must reach the reader's terminal as visible escapes: no raw ESC to recolour
//! it, no U+202E to reorder it, no tab or newline to split an agent row. The JSON keeps the
//! title as it is, since serde escapes it there.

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

/// A project whose first test is titled [`TITLE`] and whose second, with the same body, is
/// titled `plain title`: the same rows for both, so the two can be compared line for line.
fn project(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    policy_support::info(&root);
    std::fs::write(
        root.join("src/widget.test.ts"),
        "import { describe, it, expect } from 'vitest'\n\
         describe('widget', () => {\n\
         \x20 it('a\\x1b[31mred\\tx\\ny\\u202ez', () => { expect(1).toBeTruthy() })\n\
         \x20 it('plain title', () => { expect(1).toBeTruthy() })\n\
         })\n",
    )
    .unwrap();
    root
}

/// A project whose one test file is named `src/p<ESC>[31m<TAB><U+202E>q.test.ts`, so the
/// diagnostics that quote its path carry the control characters.
fn path_project(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    policy_support::info(&root);
    std::fs::write(
        root.join("src/p\u{1b}[31m\t\u{202e}q.test.ts"),
        "import { it, expect } from 'vitest'\nit('t', () => { expect(1).toBe(1) })\n",
    )
    .unwrap();
    root
}

fn stdout(args: &[&str], root: &Path) -> String {
    let output = spirolo().args(args).arg(root).output().unwrap();
    String::from_utf8(output.stdout).unwrap()
}

/// No raw ESC and no U+202E anywhere in `out`, and the title's ESC shown as `\u{1b}`.
fn assert_escaped(out: &str) {
    assert!(!out.contains('\u{1b}'), "raw ESC in:\n{out}");
    assert!(!out.contains('\u{202e}'), "raw U+202E in:\n{out}");
    assert!(out.contains("a\\u{1b}[31mred"), "no visible escape in:\n{out}");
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
    let tables = ["modules", "test_cases", "pairings", "handlers", "gates", "diagnostic"];
    for line in out.lines() {
        assert!(
            tables.contains(&line.split('\t').next().unwrap()),
            "stray line {line:?} in:\n{out}"
        );
    }
}

#[test]
fn list_prints_control_characters_in_a_diagnostic_as_visible_escapes() {
    let root = path_project("terminal-list-diagnostic");
    let out = stdout(&["list"], &root);
    assert!(!out.contains('\u{1b}'), "raw ESC in:\n{out}");
    assert!(
        out.contains("no source module paired with test file src/p\\u{1b}[31m\\u{9}\\u{202e}q"),
        "no escaped diagnostic in:\n{out}"
    );
}

#[test]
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
    assert_eq!(rows[0][3], "src/p\\u{1b}[31m\\u{9}\\u{202e}q.test.ts");
}
