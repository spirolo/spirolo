//! A walked file above [`spirolo_model::MAX_FILE_BYTES`] end to end: the binary skips it with
//! one `file_too_large` warning and every other file's findings stay as they were. The
//! boundary itself, a file exactly at the limit, is pinned in `spirolo-model`'s `walk` tests.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use spirolo_model::MAX_FILE_BYTES;

#[path = "support/policy.rs"]
mod policy_support;

fn spirolo() -> Command {
    Command::cargo_bin("spirolo").unwrap()
}

/// A project with one weak test, so a run has a finding the large file must not change.
fn project(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("vendor")).unwrap();
    policy_support::info(&root);
    std::fs::write(
        root.join("src/widget.test.ts"),
        "import { it, expect } from 'vitest'\n\
         it('exists', () => { expect(widget()).toBeTruthy() })\n",
    )
    .unwrap();
    root
}

/// A module of exactly `length` bytes: one export, then spaces the parser skips.
fn write_module(path: &Path, length: u64) {
    let head = "export const big = 1;\n";
    let padding = usize::try_from(length).unwrap() - head.len();
    std::fs::write(path, format!("{head}{}", " ".repeat(padding))).unwrap();
}

/// `spirolo <args> --format json` on `root`, with its exit code.
fn run_json(args: &[&str], root: &Path) -> (Option<i32>, Value) {
    let output = spirolo()
        .args(args)
        .args(["--format", "json"])
        .arg(root)
        .output()
        .unwrap();
    let json = serde_json::from_slice(&output.stdout).unwrap();
    (output.status.code(), json)
}

fn diagnostics_coded<'a>(json: &'a Value, code: &str) -> Vec<&'a Value> {
    json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == code)
        .collect()
}

#[test]
fn a_file_one_byte_over_the_limit_is_one_warning_and_leaves_the_other_findings_alone() {
    let root = project("file-over-limit");
    let (code_before, before) = run_json(&["check", "--all"], &root);
    assert!(
        !before["findings"].as_array().unwrap().is_empty(),
        "{before}"
    );

    write_module(&root.join("vendor/bundle.js"), MAX_FILE_BYTES + 1);
    let (code_after, after) = run_json(&["check", "--all"], &root);

    assert_eq!(code_after, code_before);
    assert_eq!(after["findings"], before["findings"]);
    let too_large = diagnostics_coded(&after, "file_too_large");
    assert_eq!(too_large.len(), 1, "{}", after["diagnostics"]);
    assert_eq!(too_large[0]["severity"], "warning");
    assert_eq!(too_large[0]["file"], "vendor/bundle.js");
    assert_eq!(
        too_large[0]["message"],
        format!(
            "vendor/bundle.js is {} bytes, above the limit of {MAX_FILE_BYTES}: not read",
            MAX_FILE_BYTES + 1
        )
    );
    let row = after["modules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["path"] == "vendor/bundle.js")
        .expect("the skipped file keeps its row");
    assert_eq!(row["parse_status"], "failed");
    assert_eq!(row["exports"], serde_json::json!([]));
}

#[test]
fn a_file_over_the_limit_is_named_once_among_the_unread_files_of_the_check_view() {
    let root = project("file-over-limit-note");
    write_module(&root.join("vendor/bundle.js"), MAX_FILE_BYTES + 1);

    let output = spirolo().arg("check").arg(&root).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let rows: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains("vendor/bundle.js"))
        .collect();
    assert_eq!(
        rows,
        [format!(
            "  vendor/bundle.js is {} bytes, above the limit of {MAX_FILE_BYTES}: not read",
            MAX_FILE_BYTES + 1
        )],
        "{stdout}"
    );
}
