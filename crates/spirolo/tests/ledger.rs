//! `spirolo flake ingest` and `spirolo flake quarantine` end to end: the run files ingest
//! writes under `.spirolo/runs/`, what `check` reads back from them, and the quarantine file
//! the ledger's flakes are merged into. The formats themselves are pinned in
//! `spirolo-inputs`; here we prove the binary finds the reports, names and writes the run
//! files, reads them back and writes the quarantine file.
//!
//! The reports are written by hand in the shape `vitest run --reporter=json` writes (checked
//! against vitest 4.1.12's report for the same one-test file), on a small project made for
//! each test.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use serde_json::Value;

#[path = "support/command.rs"]
mod command_support;
use command_support::spirolo;

/// A fresh project directory under the target tree, named after the test that asked for it,
/// holding one vitest test file. The `ledger-` prefix keeps these dirs distinct from the
/// other integration test files' (they share one `CARGO_TARGET_TMPDIR`).
fn project(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ledger-{name}"));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    write(
        &path,
        "src/clock.test.ts",
        "import { describe, expect, it } from 'vitest'\n\
         \n\
         describe('clock', () => {\n  \
           it('ticks', () => {\n    \
             expect(process.env.FLIP).toBeUndefined()\n  \
           })\n\
         })\n",
    );
    path
}

/// Write `contents` to `path` under `root`, creating parents.
fn write(root: &Path, path: &str, contents: &str) {
    let full = root.join(path);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(full, contents).unwrap();
}

/// A vitest JSON report of one run of `src/clock.test.ts` under `root`, started at
/// `started` (milliseconds since the Unix epoch), in which `clock > ticks` ended `status`
/// (`passed` or `failed`).
fn report(root: &Path, started: u64, status: &str) -> String {
    let (passed, failed) = if status == "passed" { (1, 0) } else { (0, 1) };
    let messages = if status == "passed" {
        "[]"
    } else {
        r#"["AssertionError: expected '1' to be undefined"]"#
    };
    let file = root.join("src/clock.test.ts");
    format!(
        r#"{{
  "numTotalTestSuites": 2,
  "numPassedTestSuites": {suites_passed},
  "numFailedTestSuites": {failed},
  "numPendingTestSuites": 0,
  "numTotalTests": 1,
  "numPassedTests": {passed},
  "numFailedTests": {failed},
  "numPendingTests": 0,
  "numTodoTests": 0,
  "startTime": {started},
  "success": {success},
  "testResults": [
    {{
      "assertionResults": [
        {{
          "ancestorTitles": ["clock"],
          "fullName": "clock ticks",
          "status": "{status}",
          "title": "ticks",
          "duration": 1.46,
          "failureMessages": {messages},
          "meta": {{}},
          "tags": []
        }}
      ],
      "startTime": {file_started},
      "endTime": {file_ended},
      "status": "{status}",
      "message": "",
      "name": {name}
    }}
  ]
}}
"#,
        suites_passed = 2 - failed,
        success = failed == 0,
        file_started = started + 137,
        file_ended = started + 139,
        name = Value::String(file.to_string_lossy().into_owned()),
    )
}

/// The run files under `root`'s `.spirolo/runs/`, as in-tree paths, sorted.
fn run_files(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join(".spirolo/runs")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| {
            format!(
                ".spirolo/runs/{}",
                entry.unwrap().file_name().to_string_lossy()
            )
        })
        .collect();
    names.sort();
    names
}

/// The JSON file at `path` under `root`.
fn json(root: &Path, path: &str) -> Value {
    serde_json::from_slice(&std::fs::read(root.join(path)).unwrap()).unwrap()
}

/// What `spirolo flake ingest <args>` prints on stdout, after checking it exited 0.
fn ingest(root: &Path, args: &[&str]) -> String {
    let output = spirolo()
        .args(["flake", "ingest", "--root"])
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn ingest_writes_one_run_file_per_report_and_prints_its_path() {
    let root = project("one-report");
    write(
        &root,
        "reports/run-1.json",
        &report(&root, 1_790_848_800_000, "passed"),
    );

    let stdout = ingest(&root, &["reports/*.json", "--tree-hash", "aaa111"]);

    let files = run_files(&root);
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(stdout, format!("{}\n", files[0]));
    let run = json(&root, &files[0]);
    assert_eq!(run["tree_hash"], "aaa111");
    assert_eq!(run["report"], "reports/run-1.json");
    assert_eq!(run["started_at_ms"], 1_790_848_800_000_u64);
    assert_eq!(
        run["tests"],
        serde_json::json!([{
            "file": "src/clock.test.ts",
            "title_path": ["clock", "ticks"],
            "attempt": 0,
            "outcome": "passed",
            "duration_ms": 1,
            "retries": 0,
        }])
    );
}

#[test]
fn a_run_id_names_the_run_file_of_the_one_report_ingested() {
    let root = project("run-id");
    write(
        &root,
        "reports/run-1.json",
        &report(&root, 1_790_848_800_000, "passed"),
    );

    let stdout = ingest(
        &root,
        &[
            "reports/*.json",
            "--tree-hash",
            "aaa111",
            "--run-id",
            "nightly-7",
        ],
    );

    assert_eq!(stdout, ".spirolo/runs/nightly-7.json\n");
    assert_eq!(run_files(&root), [".spirolo/runs/nightly-7.json"]);
    assert_eq!(
        json(&root, ".spirolo/runs/nightly-7.json")["run_id"],
        "nightly-7"
    );
}

#[test]
fn a_run_id_for_two_reports_is_refused_and_nothing_is_written() {
    let root = project("run-id-two");
    write(
        &root,
        "reports/run-1.json",
        &report(&root, 1_790_848_800_000, "passed"),
    );
    write(
        &root,
        "reports/run-2.json",
        &report(&root, 1_790_848_900_000, "failed"),
    );

    let output = spirolo()
        .args(["flake", "ingest", "--root"])
        .arg(&root)
        .args([
            "reports/*.json",
            "--tree-hash",
            "aaa111",
            "--run-id",
            "nightly-7",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "spirolo flake ingest: --run-id names one run, but 2 reports match; ingest them one at \
         a time\n"
    );
    assert_eq!(output.stdout, b"");
    assert_eq!(run_files(&root), Vec::<String>::new());
}

/// What `spirolo flake ingest <args>` printed on stderr, after checking it exited 2 and
/// printed nothing on stdout.
fn ingest_refused(root: &Path, args: &[&str]) -> String {
    let output = spirolo()
        .args(["flake", "ingest", "--root"])
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn globs_that_match_no_report_are_refused() {
    let root = project("no-report");

    let stderr = ingest_refused(&root, &["reports/*.json", "--tree-hash", "aaa111"]);

    assert_eq!(
        stderr,
        "spirolo flake ingest: no report matches reports/*.json\n"
    );
    assert!(!root.join(".spirolo").exists());
}

/// Every report needs a tree hash before any run file is written: here the first report's
/// sidecar names one and the second report has no sidecar.
#[test]
fn a_report_with_no_tree_hash_is_refused_and_nothing_is_written() {
    let root = project("no-tree-hash");
    write(&root, "runs/01/run.json", "{ \"tree_hash\": \"bbb222\" }\n");
    write(
        &root,
        "runs/01/report.json",
        &report(&root, 1_790_848_800_000, "passed"),
    );
    write(
        &root,
        "runs/02/report.json",
        &report(&root, 1_790_848_900_000, "passed"),
    );

    let stderr = ingest_refused(&root, &["runs/*/report.json"]);

    assert_eq!(
        stderr,
        "spirolo flake ingest: runs/02/report.json has no tree hash: pass --tree-hash, or put \
         a run.json with \"tree_hash\" beside it; spirolo does not ask git\n"
    );
    assert_eq!(run_files(&root), Vec::<String>::new());
}

/// A sidecar that does not parse is refused even when the flags name everything it would.
#[test]
fn a_sidecar_that_does_not_parse_is_refused_and_nothing_is_written() {
    let root = project("sidecar-malformed");
    write(&root, "runs/01/run.json", "{ \"tree_hash\": \n");
    write(
        &root,
        "runs/01/report.json",
        &report(&root, 1_790_848_800_000, "passed"),
    );

    let stderr = ingest_refused(&root, &["runs/01/report.json", "--tree-hash", "aaa111"]);

    // The sidecar's path is joined with the platform's separator.
    assert!(
        stderr.starts_with("spirolo flake ingest: runs/01")
            && stderr.contains("run.json is not a readable sidecar: "),
        "{stderr}"
    );
    assert_eq!(run_files(&root), Vec::<String>::new());
}

#[test]
fn two_reports_without_a_run_id_are_two_runs() {
    let root = project("two-reports");
    write(
        &root,
        "reports/run-1.json",
        &report(&root, 1_790_848_800_000, "passed"),
    );
    write(
        &root,
        "reports/run-2.json",
        &report(&root, 1_790_848_900_000, "failed"),
    );

    let stdout = ingest(&root, &["reports/*.json", "--tree-hash", "aaa111"]);

    let files = run_files(&root);
    assert_eq!(files.len(), 2, "{files:?}");
    let mut printed: Vec<&str> = stdout.lines().collect();
    printed.sort_unstable();
    assert_eq!(printed, files);
    let mut reports: Vec<Value> = files
        .iter()
        .map(|file| json(&root, file)["report"].clone())
        .collect();
    reports.sort_by_key(ToString::to_string);
    assert_eq!(reports, ["reports/run-1.json", "reports/run-2.json"]);
}

/// A report's `run.json` sidecar gives its tree hash and condition. When the sidecar records
/// the runner homes of a run that wrote several reports, the report's file name is its
/// runner home, so the same stream is recognised across run directories; a sidecar without
/// homes leaves the runner home out.
#[test]
fn a_sidecar_gives_the_tree_hash_and_its_homes_make_the_report_name_the_runner_home() {
    let root = project("sidecar");
    write(
        &root,
        "runs/01-idle/run.json",
        r#"{
  "tree_hash": "bbb222",
  "condition": "idle",
  "homes": [
    { "home": ".", "runner": "vitest" },
    { "home": "packages/cli", "runner": "vitest" }
  ]
}
"#,
    );
    write(
        &root,
        "runs/01-idle/report-root.json",
        &report(&root, 1_790_848_800_000, "passed"),
    );
    write(
        &root,
        "runs/02-load/run.json",
        "{ \"tree_hash\": \"ccc333\", \"condition\": \"load\" }\n",
    );
    write(
        &root,
        "runs/02-load/report-root.json",
        &report(&root, 1_790_848_900_000, "failed"),
    );

    ingest(&root, &["runs/*/report-*.json"]);

    let mut runs: Vec<Value> = run_files(&root)
        .iter()
        .map(|file| json(&root, file))
        .collect();
    runs.sort_by_key(|run| run["tree_hash"].to_string());
    let contexts: Vec<_> = runs
        .iter()
        .map(|run| (&run["tree_hash"], &run["condition"], run.get("runner_home")))
        .collect();
    assert_eq!(
        contexts,
        [
            (
                &Value::from("bbb222"),
                &Value::from("idle"),
                Some(&Value::from("report-root.json"))
            ),
            (&Value::from("ccc333"), &Value::from("load"), None),
        ]
    );
}

#[test]
fn the_flags_override_the_sidecar() {
    let root = project("flags-over-sidecar");
    write(
        &root,
        "runs/01-idle/run.json",
        "{ \"tree_hash\": \"bbb222\", \"condition\": \"idle\", \"runner_home\": \"packages/web\" }\n",
    );
    write(
        &root,
        "runs/01-idle/report.json",
        &report(&root, 1_790_848_800_000, "passed"),
    );

    ingest(
        &root,
        &[
            "runs/01-idle/report.json",
            "--tree-hash",
            "aaa111",
            "--condition",
            "load",
            "--runner-home",
            "packages/cli",
        ],
    );

    let files = run_files(&root);
    assert_eq!(files.len(), 1, "{files:?}");
    let run = json(&root, &files[0]);
    assert_eq!(
        (&run["tree_hash"], &run["condition"], &run["runner_home"]),
        (
            &Value::from("aaa111"),
            &Value::from("load"),
            &Value::from("packages/cli")
        )
    );
}

/// A `JUnit` report as vitest 4.1.12 writes it (`vitest run --reporter=junit`) for the same
/// one-test file, with `clock > ticks` passing.
const JUNIT_REPORT: &str = r#"<?xml version="1.0" encoding="UTF-8" ?>
<testsuites name="vitest tests" tests="1" failures="0" errors="0" time="0.002758353">
    <testsuite name="src/clock.test.ts" timestamp="2026-10-01T08:00:00.137Z" hostname="ci" tests="1" failures="0" errors="0" skipped="0" time="0.002758353">
        <testcase classname="src/clock.test.ts" name="clock &gt; ticks" time="0.001439541">
        </testcase>
    </testsuite>
</testsuites>
"#;

#[test]
fn an_xml_report_is_read_as_junit() {
    let root = project("junit");
    write(&root, "reports/junit.xml", JUNIT_REPORT);

    let stdout = ingest(&root, &["reports/junit.xml", "--tree-hash", "aaa111"]);

    let files = run_files(&root);
    assert_eq!(stdout, format!("{}\n", files[0]));
    let run = json(&root, &files[0]);
    assert_eq!(run["report"], "reports/junit.xml");
    let tests: Vec<_> = run["tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|test| (&test["file"], &test["title_path"], &test["outcome"]))
        .collect();
    assert_eq!(
        tests,
        [(
            &Value::from("src/clock.test.ts"),
            &serde_json::json!(["clock", "ticks"]),
            &Value::from("passed")
        )]
    );
}

/// `spirolo flake quarantine <root>`'s output.
fn quarantine(root: &Path) -> std::process::Output {
    spirolo()
        .args(["flake", "quarantine"])
        .arg(root)
        .output()
        .unwrap()
}

/// Ingest one report per `(tree hash, started, status)` run of `clock > ticks`.
fn ingest_runs(root: &Path, runs: &[(&str, u64, &str)]) {
    for (index, (tree_hash, started, status)) in runs.iter().enumerate() {
        let name = format!("reports/run-{index}.json");
        write(root, &name, &report(root, *started, status));
        ingest(root, &[&name, "--tree-hash", tree_hash]);
    }
}

#[test]
fn quarantine_writes_the_flake_the_run_files_show_with_its_counts() {
    let root = project("quarantine");
    ingest_runs(
        &root,
        &[
            ("aaa111", 1_790_848_800_000, "passed"),
            ("aaa111", 1_790_848_900_000, "failed"),
            ("aaa111", 1_790_849_000_000, "passed"),
        ],
    );

    let output = quarantine(&root);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b".spirolo/quarantine.json\n");
    assert_eq!(
        json(&root, ".spirolo/quarantine.json"),
        serde_json::json!({
            "version": 1,
            "entries": [{
                "file": "src/clock.test.ts",
                "test": ["clock", "ticks"],
                "tree_hash_first_seen": "aaa111",
                "added": "ledger",
                "evidence": [{ "tree_hash": "aaa111", "passed": 2, "failed": 1 }],
            }],
        })
    );
}

/// Only a missing quarantine file is a new one: a file that is there but cannot be read (a
/// directory in its place here) stops the command with what went wrong.
#[test]
fn a_quarantine_file_that_cannot_be_read_is_an_error_not_a_new_file() {
    let root = project("quarantine-unreadable");
    std::fs::create_dir_all(root.join(".spirolo/quarantine.json")).unwrap();

    let output = quarantine(&root);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("spirolo flake quarantine: cannot read .spirolo/quarantine.json: "),
        "{stderr}"
    );
    assert_eq!(output.stdout, b"");
}

/// A quarantine file that does not parse may hold entries written by hand, so it stops the
/// command and is not replaced.
#[test]
fn a_quarantine_file_that_does_not_parse_is_left_as_it_is() {
    let root = project("quarantine-malformed");
    ingest_runs(
        &root,
        &[
            ("aaa111", 1_790_848_800_000, "passed"),
            ("aaa111", 1_790_848_900_000, "failed"),
        ],
    );
    write(&root, ".spirolo/quarantine.json", "{ \"version\": 1,\n");

    let output = quarantine(&root);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with(
            "spirolo flake quarantine: .spirolo/quarantine.json is not a readable quarantine \
             file, so it is left as it is: "
        ),
        "{stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".spirolo/quarantine.json")).unwrap(),
        "{ \"version\": 1,\n"
    );
}

/// A test that flipped on two trees was first seen on the tree whose earliest run started
/// first, here the one whose hash sorts last and whose last run started last.
#[test]
fn a_flake_on_two_trees_is_first_seen_on_the_tree_that_ran_first() {
    let root = project("first-seen");
    ingest_runs(
        &root,
        &[
            ("fff999", 1_790_848_800_000, "passed"),
            ("aaa111", 1_790_848_850_000, "passed"),
            ("aaa111", 1_790_848_900_000, "failed"),
            ("fff999", 1_790_848_950_000, "failed"),
        ],
    );

    let output = quarantine(&root);

    assert_eq!(output.status.code(), Some(0));
    let entries = &json(&root, ".spirolo/quarantine.json")["entries"];
    assert_eq!(entries[0]["tree_hash_first_seen"], "fff999");
    assert_eq!(
        entries[0]["evidence"],
        serde_json::json!([
            { "tree_hash": "aaa111", "passed": 1, "failed": 1 },
            { "tree_hash": "fff999", "passed": 1, "failed": 1 },
        ])
    );
}

/// `check` reads back the `.json` files under `.spirolo/runs/` and nothing else there, so a
/// note kept beside them is not a run file it cannot read.
#[test]
fn check_reads_the_json_run_files_and_skips_other_files_beside_them() {
    let root = project("read-back");
    ingest_runs(&root, &[("aaa111", 1_790_848_800_000, "passed")]);
    write(
        &root,
        ".spirolo/runs/README.md",
        "Runs of the nightly job.\n",
    );

    let output = spirolo()
        .args(["flake", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();

    let view: Value = serde_json::from_slice(&output.stdout).unwrap();
    let runs: Vec<_> = view["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| {
            (
                &run["file"],
                &run["title"],
                &run["outcome"],
                &run["tree_hash"],
            )
        })
        .collect();
    assert_eq!(
        runs,
        [(
            &Value::from("src/clock.test.ts"),
            &Value::from("clock > ticks"),
            &Value::from("passed"),
            &Value::from("aaa111"),
        )]
    );
    let codes: Vec<_> = view["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| &diagnostic["code"])
        .collect();
    assert!(
        !codes.contains(&&Value::from("run_file_unreadable")),
        "{codes:?}"
    );
}

/// A run file cut short is one diagnostic naming it, and the run files beside it are still
/// read. The cut file is written for this test. Its name sorts before every run id (32
/// lowercase hex digits), so the good run file is read after it, not before.
#[test]
fn a_run_file_that_does_not_parse_is_a_diagnostic_and_the_others_are_read() {
    let root = project("read-back-unreadable");
    ingest_runs(&root, &[("aaa111", 1_790_848_800_000, "passed")]);
    write(&root, ".spirolo/runs/0-cut.json", "{\n  \"version\": 1,\n");

    let output = spirolo()
        .args(["flake", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();

    let view: Value = serde_json::from_slice(&output.stdout).unwrap();
    let diagnostics: Vec<_> = view["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["code"].as_str().unwrap().starts_with("run_"))
        .map(|diagnostic| (&diagnostic["code"], &diagnostic["file"]))
        .collect();
    assert_eq!(
        diagnostics,
        [(
            &Value::from("run_file_unreadable"),
            &Value::from(".spirolo/runs/0-cut.json")
        )]
    );
    assert_eq!(view["runs"].as_array().unwrap().len(), 1);
}
