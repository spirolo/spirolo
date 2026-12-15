//! `spirolo impact --changed`: the changed files read from a list, one per line, from a file
//! or from stdin for `-`. The project is `tests/fixtures/mcp-project`, a small Vitest
//! project of one source module and the test file that imports it.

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
