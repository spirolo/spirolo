//! `spirolo check` gives the same bytes for the same project wherever it sits on disk and
//! however many threads parse it.
//!
//! The model parses files on a rayon pool and sorts its tables afterwards, so neither the
//! absolute path of the root nor the order in which threads finish may reach the output. The
//! other byte-equality tests run one tree twice in one place with one thread count; this one
//! copies a fixture that yields findings in several families into two directories whose
//! absolute paths differ in length, and runs each copy with one thread and with rayon's
//! default.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use assert_cmd::Command;

fn spirolo() -> Command {
    Command::cargo_bin("spirolo").unwrap()
}

/// Copy the directory `from` into `to`, recursively.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Two copies of `m6-flake-narrowed` under the target tree: one at a short path, one nested
/// under longer directory names, so every absolute path in the second is longer. The folder
/// name is this file's own: other integration test files share `CARGO_TARGET_TMPDIR`, run in
/// parallel under nextest, and already use `determinism`.
fn two_copies() -> [PathBuf; 2] {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/m6-flake-narrowed");
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("copies-and-threads");
    let _ = std::fs::remove_dir_all(&base);
    let copies = [
        base.join("a"),
        base.join("a-much-longer-directory-name/and-a-second-level/project"),
    ];
    for copy_root in &copies {
        copy(&fixture, copy_root);
    }
    copies
}

/// `check --all --format <format>` on `root`, with `threads` rayon threads or, for `None`,
/// rayon's default (one per core).
fn check(root: &Path, format: &str, threads: Option<&str>) -> Vec<u8> {
    let mut command = spirolo();
    command
        .args(["check", "--all", "--format", format])
        .arg(root)
        .env_remove("RAYON_NUM_THREADS");
    if let Some(threads) = threads {
        command.env("RAYON_NUM_THREADS", threads);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.code().is_some_and(|code| code <= 1),
        "check ran to a verdict on {}: {output:?}",
        root.display()
    );
    output.stdout
}

#[test]
fn json_and_sarif_are_byte_identical_across_copies_and_thread_counts() {
    let copies = two_copies();

    let json = check(&copies[0], "json", Some("1"));
    let report: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let mut rules: Vec<&str> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["rule"].as_str().unwrap())
        .collect();
    rules.sort_unstable();
    rules.dedup();
    assert!(
        rules.len() >= 3,
        "the fixture yields findings from several rules, so the compared reports are not \
         empty: {rules:?}"
    );

    for format in ["json", "sarif"] {
        let reference = check(&copies[0], format, Some("1"));
        for root in &copies {
            for threads in [Some("1"), None] {
                let output = check(root, format, threads);
                assert!(
                    output == reference,
                    "{format} from {} with {} differs from {format} from {} with one thread:\n{}",
                    root.display(),
                    threads.map_or("rayon's default thread count", |_| "one thread"),
                    copies[0].display(),
                    first_difference(&reference, &output)
                );
            }
        }
    }
}

/// The first line on which `expected` and `got` differ, both sides, for the failure message.
fn first_difference(expected: &[u8], got: &[u8]) -> String {
    let expected = String::from_utf8_lossy(expected);
    let got = String::from_utf8_lossy(got);
    let mut expected_lines = expected.lines();
    let mut got_lines = got.lines();
    let mut number = 1;
    loop {
        match (expected_lines.next(), got_lines.next()) {
            (Some(left), Some(right)) if left == right => number += 1,
            (None, None) => return "same lines, different bytes".to_owned(),
            (left, right) => {
                return format!(
                    "line {number}:\n  expected: {}\n  got:      {}",
                    left.unwrap_or("<end of output>"),
                    right.unwrap_or("<end of output>")
                );
            }
        }
    }
}
