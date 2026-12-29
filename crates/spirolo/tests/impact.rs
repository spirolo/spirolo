//! `spirolo impact --changed`: the changed files read from a list, one per line, from a file
//! or from stdin for `-`. The project is `tests/fixtures/mcp-project`, a small Vitest
//! project of one source module and the test file that imports it. Then what the views say when
//! a file of the project could not be read.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

#[path = "support/command.rs"]
mod command_support;
use command_support::spirolo;

/// A private copy of the fixture project, named after the test that asked for it, with the
/// changed-file list `list` written beside its sources. The `impact-` prefix keeps these dirs
/// distinct from the other integration test files' (they share one `CARGO_TARGET_TMPDIR`).
fn project(name: &str, list: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("impact-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp-project");
    for file in ["package.json", "src/price.ts", "src/price.test.ts"] {
        let to = root.join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(source.join(file), to).unwrap();
    }
    std::fs::write(root.join("changed.txt"), list).unwrap();
    root
}

/// The `impact --format json` view of `root` with `args` added, run from `root` and fed
/// `stdin`.
fn impact(root: &Path, args: &[&str], stdin: &str) -> Value {
    let output = spirolo()
        .args(["impact", "--format", "json"])
        .args(args)
        .current_dir(root)
        .write_stdin(stdin)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_changed_list_file_names_the_changed_files() {
    let root = project("list-file", "src/price.ts\n");

    let view = impact(&root, &["--changed", "changed.txt"], "");

    assert_eq!(view["changed"], json!(["src/price.ts"]));
    assert_eq!(view["diagnostics"], json!([]));
    assert_eq!(view["selected"][0]["file"], "src/price.test.ts");
}

#[test]
fn a_changed_list_of_a_dash_is_read_from_stdin() {
    let root = project("list-stdin", "");

    let view = impact(&root, &["--changed", "-"], "src/price.ts\n");

    assert_eq!(view["changed"], json!(["src/price.ts"]));
    assert_eq!(view["diagnostics"], json!([]));
    assert_eq!(view["selected"][0]["file"], "src/price.test.ts");
}

/// A list written by hand may hold empty lines and lines of spaces; neither names a file.
#[test]
fn blank_lines_in_a_changed_list_are_skipped() {
    let root = project("list-blank-lines", "\n  \nsrc/price.ts\n\n");

    let view = impact(&root, &["--changed", "changed.txt"], "");

    assert_eq!(view["changed"], json!(["src/price.ts"]));
    assert_eq!(view["diagnostics"], json!([]));
}

/// The fixture project with its one test file broken: a syntax error the parser does not get
/// past, so the file that imports `src/price.ts` is one Spirolo could not read.
fn broken_test_project(name: &str) -> PathBuf {
    let root = project(name, "");
    std::fs::write(
        root.join("src/price.test.ts"),
        "import { total } from './price'\n\nit('adds the prices', () => {\n  expect(total([1, 2])).toBe(;\n})\n",
    )
    .unwrap();
    root
}

/// The exit code, stdout and stderr of `spirolo` with `args`, run from `root`.
fn run(root: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let output = spirolo().args(args).current_dir(root).output().unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// What `spirolo check` prints about the files it could not read: the line that counts them
/// and the indented lines that name them.
fn check_unread_warning(root: &Path) -> String {
    let (_, report, _) = run(root, &["check"]);
    let mut lines = report.lines().skip_while(|line| !line.starts_with("! "));
    let mut warning = format!("{}\n", lines.next().expect("check warns of an unread file"));
    for line in lines.take_while(|line| line.starts_with("  ")) {
        warning.push_str(line);
        warning.push('\n');
    }
    assert!(warning.contains("src/price.test.ts"), "{report}");
    warning
}

#[test]
fn the_human_view_names_a_test_file_it_could_not_read_as_check_does() {
    let root = broken_test_project("unread-human");

    let (code, view, _) = run(&root, &["impact", "src/price.ts"]);

    assert_eq!(code, Some(0));
    let warning = check_unread_warning(&root);
    assert!(
        view.ends_with(&warning),
        "no {warning:?} at the end of:\n{view}"
    );
}

/// The broken file is the one test that imports the changed file: whether a test reaches it is
/// not known, so the view speaks only for the files that were read.
#[test]
fn the_human_view_does_not_claim_no_test_reaches_a_file_when_a_test_was_not_read() {
    let root = broken_test_project("unread-claim");

    let (_, view, _) = run(&root, &["impact", "src/price.ts"]);

    assert!(!view.contains("no test file reaches them"), "{view}");
    assert!(
        view.contains("unreached (no test file that was read reaches them):\n  src/price.ts\n"),
        "{view}"
    );
}

/// A changed path the model does not know keeps its own entry beside the broken file's.
#[test]
fn the_json_diagnostics_carry_the_entry_check_has_for_a_file_that_was_not_read() {
    let root = broken_test_project("unread-json");
    let (_, report, _) = run(&root, &["check", "--format", "json"]);
    let report: Value = serde_json::from_str(&report).unwrap();
    let unread = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["file"] == "src/price.test.ts")
        .expect("check has an entry for the broken file");

    let view = impact(&root, &["src/price.ts", "src/gone.ts"], "");

    let diagnostics = view["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 2, "{view}");
    assert_eq!(diagnostics[0]["code"], "impact_path_unknown");
    assert_eq!(&diagnostics[1], unread);
}

/// The human view names three files and counts the rest; the document leaves none out. Its
/// entries are sorted by code before path, so the manifest comes ahead of the test files.
#[test]
fn the_json_diagnostics_carry_every_file_that_was_not_read() {
    let root = broken_test_project("unread-json-every");
    std::fs::create_dir(root.join("a")).unwrap();
    for name in ["a", "b", "c"] {
        std::fs::copy(
            root.join("src/price.test.ts"),
            root.join(format!("a/{name}.test.ts")),
        )
        .unwrap();
    }
    std::fs::write(root.join("package.json"), "{ broken").unwrap();

    let view = impact(&root, &["src/price.ts"], "");

    let entries: Vec<(&str, &str)> = view["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["code"].as_str().unwrap(),
                entry["file"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            ("manifest_invalid", "package.json"),
            ("parse_failed", "a/a.test.ts"),
            ("parse_failed", "a/b.test.ts"),
            ("parse_failed", "a/c.test.ts"),
            ("parse_failed", "src/price.test.ts"),
        ]
    );
}

/// The list goes into a runner's arguments, so the warning is not on stdout, and a runner that
/// is given nothing is told why on stderr.
#[test]
fn print_keeps_a_clean_list_on_stdout_and_warns_of_an_unread_file_on_stderr() {
    let root = broken_test_project("unread-print");
    let warning = check_unread_warning(&root);

    assert_eq!(
        run(&root, &["impact", "--print", "src/price.ts"]),
        (Some(0), String::new(), warning)
    );

    std::fs::write(
        root.join("src/basket.test.ts"),
        "import { total } from './price'\n\nit('adds one price', () => {\n  expect(total([1])).toBe(1)\n})\n",
    )
    .unwrap();
    let warning = check_unread_warning(&root);

    assert_eq!(
        run(&root, &["impact", "--print", "src/basket.test.ts"]),
        (Some(0), "src/basket.test.ts\n".to_owned(), warning)
    );
}
