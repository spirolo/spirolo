//! The inputs the binary finds and reads from disk for the parser crates: the churn log
//! `impact --hotspots` ranks by, the `__snapshots__/*.snap` files `stale-snapshot` reads,
//! and the reports `inputs.mutation` and `flake ingest` name. Each test runs the binary on a
//! small project made for it.
//!
//! The churn log is what `git log --numstat --format=` (git 2.43.0) printed for two commits
//! of `src/price.ts` in a scratch repository. The `.snap` file is what vitest 4.1.12 wrote
//! for `widget.test.ts` before its second test was deleted, after which `CI=true vitest run`
//! reported `Snapshots 1 obsolete`.

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;

fn spirolo() -> Command {
    Command::cargo_bin("spirolo").unwrap()
}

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
