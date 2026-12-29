//! The inputs the binary finds and reads from disk for the parser crates: the churn log
//! `impact --hotspots` ranks by, the `__snapshots__/*.snap` files `stale-snapshot` reads,
//! and the reports `inputs.mutation` and `flake ingest` name. Each test runs the binary on a
//! small project made for it.
//!
//! The churn log is what `git log --numstat --format=` (git 2.43.0) printed for two commits
//! of `src/price.ts` in a scratch repository. The `.snap` file is what vitest 4.1.12 wrote
//! for `widget.test.ts` before its second test was deleted, after which `CI=true vitest run`
//! reported `Snapshots 1 obsolete`.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use serde_json::Value;

#[path = "support/command.rs"]
mod command_support;
use command_support::spirolo;

/// A fresh project directory under the target tree, named after the test that asked for it.
/// The `inputs-` prefix keeps these dirs distinct from the other integration test files'
/// (they share one `CARGO_TARGET_TMPDIR`).
fn project(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("inputs-{name}"));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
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

// ------------------------------------------------------------------ churn

/// A source module of complexity 3 that no test reaches.
const PRICE: &str = "\
export function round(value: number): number {
  if (value < 0) {
    return -Math.round(-value)
  }
  return Math.round(value)
}
export const unit = 1
";

/// Two commits of `src/price.ts`: 6 lines added, then 1, so its churn is 7 + 1.
const CHURN: &str = "1\t0\tsrc/price.ts\n6\t0\tsrc/price.ts\n";

/// A project holding [`PRICE`] and nothing else.
fn price_project(name: &str) -> PathBuf {
    let root = project(name);
    write(&root, "src/price.ts", PRICE);
    root
}

/// The `impact --hotspots --format json` view of `root` with `args` added, fed `stdin`.
fn hotspots(root: &Path, args: &[&str], stdin: &str) -> Value {
    let output = spirolo()
        .args(["impact", "--hotspots", "--format", "json", "--root"])
        .arg(root)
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
fn a_churn_file_named_by_the_flag_counts_its_lines_into_the_ranking() {
    let root = price_project("churn-file");
    write(&root, "churn.txt", CHURN);

    let view = hotspots(&root, &["--churn", "churn.txt"], "");

    assert_eq!(view["diagnostics"], serde_json::json!([]));
    assert_eq!(view["hotspots"][0]["file"], "src/price.ts");
    assert_eq!(view["hotspots"][0]["churn"], 8);
}

#[test]
fn a_churn_flag_of_a_dash_reads_the_log_from_stdin() {
    let root = price_project("churn-stdin");

    let view = hotspots(&root, &["--churn", "-"], CHURN);

    assert_eq!(view["diagnostics"], serde_json::json!([]));
    assert_eq!(view["hotspots"][0]["churn"], 8);
}

/// Without `--churn`, the file `inputs.churn` names is read from the project root, not from
/// the directory the command runs in.
#[test]
fn the_churn_file_the_config_names_is_read_from_the_root() {
    let root = price_project("churn-config");
    write(&root, "churn.txt", CHURN);
    write(
        &root,
        ".spirolorc.jsonc",
        "{ \"inputs\": { \"churn\": \"churn.txt\" } }\n",
    );

    let output = spirolo()
        .args(["impact", "--hotspots", "--format", "json", "--root"])
        .arg(&root)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0));
    let view: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(view["diagnostics"], serde_json::json!([]));
    assert_eq!(view["hotspots"][0]["churn"], 8);
}

/// A line that is not `added<TAB>deleted<TAB>path` is one diagnostic beside the ranking, and
/// the lines around it still count. The line is written for this test, between the two of
/// [`CHURN`].
#[test]
fn a_churn_line_that_is_not_numstat_is_a_diagnostic_beside_the_ranking() {
    let root = price_project("churn-line-unreadable");
    write(
        &root,
        "churn.txt",
        "1\t0\tsrc/price.ts\nseven\t0\tsrc/price.ts\n6\t0\tsrc/price.ts\n",
    );

    let view = hotspots(&root, &["--churn", "churn.txt"], "");

    let codes: Vec<_> = view["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| (&diagnostic["code"], &diagnostic["file"]))
        .collect();
    assert_eq!(
        codes,
        [(
            &Value::from("churn_line_unreadable"),
            &Value::from("churn.txt")
        )]
    );
    assert_eq!(view["hotspots"][0]["churn"], 8);
}

// -------------------------------------------------------------- snapshots

/// `widget.test.ts` after its test `was removed` was deleted.
const WIDGET_TEST: &str = "\
import { expect, it } from 'vitest'

it('renders', () => {
  expect({ label: 'ok' }).toMatchSnapshot()
})
";

/// The `.snap` vitest wrote for `widget.test.ts` while it still held `was removed`.
const WIDGET_SNAP: &str = "\
// Vitest Snapshot v1, https://vitest.dev/guide/snapshot.html

exports[`renders 1`] = `
{
  \"label\": \"ok\",
}
`;

exports[`was removed 1`] = `1`;
";

/// Each `stale-snapshot` finding of `check --all --format json` on `root`, as its file,
/// line and kind.
fn stale_snapshots(root: &Path) -> Vec<(String, u64, String)> {
    let output = spirolo()
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--rule",
            "stale-snapshot",
        ])
        .arg(root)
        .output()
        .unwrap();
    let view: Value = serde_json::from_slice(&output.stdout).unwrap();
    view["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| {
            let kind = finding["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .find(|evidence| evidence["key"] == "kind")
                .map_or_else(String::new, |evidence| {
                    evidence["value"].as_str().unwrap().to_owned()
                });
            (
                finding["file"].as_str().unwrap().to_owned(),
                finding["line"].as_u64().unwrap(),
                kind,
            )
        })
        .collect()
}

#[test]
fn a_snap_file_beside_its_test_file_is_read() {
    let root = project("snapshot");
    write(&root, "src/widget.test.ts", WIDGET_TEST);
    write(&root, "src/__snapshots__/widget.test.ts.snap", WIDGET_SNAP);

    assert_eq!(
        stale_snapshots(&root),
        [(
            "src/__snapshots__/widget.test.ts.snap".to_owned(),
            9,
            "stale-entry".to_owned(),
        )]
    );
}

#[test]
fn a_snap_file_beside_a_test_file_at_the_root_is_read() {
    let root = project("snapshot-at-root");
    write(&root, "widget.test.ts", WIDGET_TEST);
    write(&root, "__snapshots__/widget.test.ts.snap", WIDGET_SNAP);

    assert_eq!(
        stale_snapshots(&root),
        [(
            "__snapshots__/widget.test.ts.snap".to_owned(),
            9,
            "stale-entry".to_owned(),
        )]
    );
}

#[test]
fn a_snap_file_in_a_dot_directory_is_read() {
    let root = project("snapshot-dot-directory");
    write(&root, ".github/scripts/widget.test.ts", WIDGET_TEST);
    write(
        &root,
        ".github/scripts/__snapshots__/widget.test.ts.snap",
        WIDGET_SNAP,
    );

    assert_eq!(
        stale_snapshots(&root),
        [(
            ".github/scripts/__snapshots__/widget.test.ts.snap".to_owned(),
            9,
            "stale-entry".to_owned(),
        )]
    );
}

/// A `.snap` whose test file is gone has no sibling, so the whole file is one finding.
#[test]
fn a_snap_file_whose_test_file_is_gone_is_an_orphan() {
    let root = project("snapshot-orphan");
    write(&root, "src/__snapshots__/widget.test.ts.snap", WIDGET_SNAP);

    assert_eq!(
        stale_snapshots(&root),
        [(
            "src/__snapshots__/widget.test.ts.snap".to_owned(),
            1,
            "orphan-file".to_owned(),
        )]
    );
}

/// No snapshot is kept in a dependency or in git's own directory, so a `.snap` there is not
/// read, even with no ignore file to say so.
#[test]
fn a_snap_file_under_node_modules_or_git_is_not_read() {
    let root = project("snapshot-pruned");
    write(&root, "src/widget.test.ts", WIDGET_TEST);
    write(&root, "src/__snapshots__/widget.test.ts.snap", WIDGET_SNAP);
    write(
        &root,
        "node_modules/widget-kit/__snapshots__/widget.test.ts.snap",
        WIDGET_SNAP,
    );
    write(&root, ".git/__snapshots__/widget.test.ts.snap", WIDGET_SNAP);

    assert_eq!(
        stale_snapshots(&root),
        [(
            "src/__snapshots__/widget.test.ts.snap".to_owned(),
            9,
            "stale-entry".to_owned(),
        )]
    );
}

/// Each diagnostic of `check --all --format json` on `root` whose code starts with `prefix`,
/// as its code and file.
fn diagnostics(root: &Path, prefix: &str) -> Vec<(String, String)> {
    let output = spirolo()
        .args(["check", "--all", "--format", "json"])
        .arg(root)
        .output()
        .unwrap();
    let view: Value = serde_json::from_slice(&output.stdout).unwrap();
    view["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["code"].as_str().unwrap().starts_with(prefix))
        .map(|diagnostic| {
            (
                diagnostic["code"].as_str().unwrap().to_owned(),
                diagnostic["file"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// A key with no ordinal after the test name is not one vitest writes: the line is written
/// for this test, after the entries of [`WIDGET_SNAP`].
#[test]
fn a_snap_key_with_no_ordinal_is_a_diagnostic_of_check() {
    let root = project("snapshot-malformed-key");
    write(&root, "src/widget.test.ts", WIDGET_TEST);
    write(
        &root,
        "src/__snapshots__/widget.test.ts.snap",
        &format!("{WIDGET_SNAP}\nexports[`renders`] = `1`;\n"),
    );

    assert_eq!(
        diagnostics(&root, "snapshot_"),
        [(
            "snapshot_key_malformed".to_owned(),
            "src/__snapshots__/widget.test.ts.snap".to_owned(),
        )]
    );
}

// ---------------------------------------------------------------- reports

/// A mutation report holding only the three keys mutation-testing-report-schema 3.9.0
/// requires.
const MUTATION_REPORT: &str =
    "{\"schemaVersion\": \"1.0\", \"thresholds\": {\"high\": 80, \"low\": 60}, \"files\": {}}\n";

/// Reports are often kept in ignored directories, so the walk for them reads no ignore
/// file, but none is ever kept in a dependency or in git's own directory.
#[test]
fn a_mutation_report_under_node_modules_or_git_is_not_read() {
    let root = project("reports-pruned");
    write(&root, "reports/mutation/mutation.json", MUTATION_REPORT);
    write(&root, ".gitignore", "reports/\n");
    write(
        &root,
        "node_modules/kit/reports/mutation/mutation.json",
        MUTATION_REPORT,
    );
    write(
        &root,
        ".git/reports/mutation/mutation.json",
        MUTATION_REPORT,
    );

    let output = spirolo()
        .args(["check", "--all", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();

    let view: Value = serde_json::from_slice(&output.stdout).unwrap();
    let paths: Vec<_> = view["mutation_reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|report| &report["path"])
        .collect();
    assert_eq!(paths, [&Value::from("reports/mutation/mutation.json")]);
}
