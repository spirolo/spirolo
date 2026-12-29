//! `spirolo list` end to end with mutation reports (Seam 2): the binary reads the reports
//! `inputs.mutation` names, joins their tests to the model and shows the `Mutants` table,
//! with a diagnostic for every report the rule cannot use.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use serde_json::Value;

#[path = "support/command.rs"]
mod command_support;
use command_support::spirolo;

/// Write `contents` to `root/relative`, creating parent directories.
fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// A fixture with three reports at Stryker's default path under three packages: a whole
/// per-test report whose one test joins the model, a bailed report, and a report with no
/// per-test data. Returns the project root.
fn fixture(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    // Package a: a real test the good report names, so its test row joins.
    write(
        &root,
        "packages/a/src/add.ts",
        "export const add = (a, b) => a + b\n",
    );
    write(
        &root,
        "packages/a/src/add.test.ts",
        "import { describe, it, expect } from 'vitest'\n\
         describe('add', () => {\n  it('adds two numbers', () => { expect(add(1, 2)).toBe(3) })\n})\n",
    );
    write(
        &root,
        "packages/a/reports/mutation/mutation.json",
        &good_report(),
    );
    write(
        &root,
        "packages/b/reports/mutation/mutation.json",
        &bailed_report(),
    );
    write(
        &root,
        "packages/c/reports/mutation/mutation.json",
        &no_per_test_report(),
    );
    root
}

fn good_report() -> String {
    r#"{
  "schemaVersion": "1.0",
  "framework": {"name": "StrykerJS", "version": "9.6.1"},
  "config": {"disableBail": true},
  "files": {
    "src/add.ts": {
      "source": "export const add = (a, b) => a + b\n",
      "mutants": [
        {"id": "0", "mutatorName": "ArithmeticOperator",
         "location": {"start": {"line": 1, "column": 30}, "end": {"line": 1, "column": 35}},
         "status": "Killed", "coveredBy": ["t0"], "killedBy": ["t0"]}
      ]
    }
  },
  "testFiles": {
    "src/add.test.ts": {
      "tests": [{"id": "t0", "name": "add adds two numbers"}]
    }
  }
}"#
    .to_owned()
}

fn bailed_report() -> String {
    r#"{
  "schemaVersion": "1.0",
  "framework": {"name": "StrykerJS", "version": "9.6.1"},
  "config": {"disableBail": false},
  "files": {
    "src/sub.ts": {
      "source": "export const sub = (a, b) => a - b\n",
      "mutants": [
        {"id": "0", "mutatorName": "ArithmeticOperator",
         "location": {"start": {"line": 1, "column": 30}, "end": {"line": 1, "column": 35}},
         "status": "Killed", "coveredBy": ["t0", "t1"], "killedBy": ["t0"]}
      ]
    }
  },
  "testFiles": {
    "src/sub.test.ts": {
      "tests": [{"id": "t0", "name": "sub > subtracts"}, {"id": "t1", "name": "sub > by zero"}]
    }
  }
}"#
    .to_owned()
}

fn no_per_test_report() -> String {
    r#"{
  "schemaVersion": "1.0",
  "framework": {"name": "StrykerJS", "version": "9.6.1"},
  "config": {"disableBail": true},
  "files": {
    "src/mul.ts": {
      "source": "export const mul = (a, b) => a * b\n",
      "mutants": [
        {"id": "0", "mutatorName": "ArithmeticOperator",
         "location": {"start": {"line": 1, "column": 30}, "end": {"line": 1, "column": 35}},
         "status": "Survived"}
      ]
    }
  }
}"#
    .to_owned()
}

fn list_json(root: &Path) -> Value {
    let output = spirolo()
        .args(["list", "--format", "json"])
        .arg(root)
        .output()
        .unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn list_json_shows_the_mutants_table_and_diagnoses_the_unusable_reports() {
    let root = fixture("mutation-list");
    let json = list_json(&root);

    // The schema version is unchanged: adding a table never bumps it.
    assert_eq!(json["schema_version"], serde_json::json!(2));

    // Every report is a row; the mutants table carries every report's mutant.
    assert_eq!(json["mutation_reports"].as_array().unwrap().len(), 3);
    assert_eq!(json["mutants"].as_array().unwrap().len(), 3);

    // The good report's one test joins the model test.
    let joined: Vec<&Value> = json["mutation_tests"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| !t["joined"].is_null())
        .collect();
    assert_eq!(joined.len(), 1);
    assert_eq!(joined[0]["name"], serde_json::json!("add adds two numbers"));

    // Exactly the bailed and the no-per-test report earn a diagnostic.
    let codes: Vec<&str> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["code"].as_str())
        .filter(|c| c.starts_with("mutation_report"))
        .collect();
    assert!(
        codes.contains(&"mutation_report_bailed"),
        "codes: {codes:?}"
    );
    assert!(
        codes.contains(&"mutation_report_no_per_test"),
        "codes: {codes:?}"
    );
}

#[test]
fn two_runs_over_the_same_tree_are_byte_identical() {
    let root = fixture("mutation-determinism");
    let first = spirolo()
        .args(["list", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();
    let second = spirolo()
        .args(["list", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn a_mutation_glob_that_matches_nothing_is_an_empty_table_not_an_error() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mutation-empty");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    write(
        &root,
        ".spirolorc.jsonc",
        "{ \"inputs\": { \"mutation\": [\"nowhere/**/mutation.json\"] } }\n",
    );

    let json = list_json(&root);
    assert_eq!(json["mutants"], serde_json::json!([]));
    assert_eq!(json["mutation_reports"], serde_json::json!([]));
    assert_eq!(json["mutation_tests"], serde_json::json!([]));
}

#[test]
fn a_skipped_mutation_record_is_a_note_in_the_check_view() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mutation-record-note");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    write(
        &root,
        "reports/mutation/mutation.json",
        r#"{"files": {"src/add.ts": {"mutants": [{"status": "Survived"}]}}}"#,
    );

    let output = spirolo().arg("check").arg(&root).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let notes: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains("is not readable and was skipped"))
        .collect();
    assert_eq!(
        notes,
        [
            " note   reports/mutation/mutation.json: mutant 0 of file `src/add.ts` is not \
             readable and was skipped: missing field `id`"
        ],
        "{stdout}"
    );
}

#[test]
fn a_mutant_location_out_of_range_is_a_note_in_the_check_view() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mutation-location-note");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    write(
        &root,
        "reports/mutation/mutation.json",
        r#"{"files": {"src/add.ts": {"source": "ab\ncd\n", "mutants": [{"id": "0",
            "status": "Survived",
            "location": {"start": {"line": 1, "column": 9}, "end": {"line": 2, "column": 2}}}]}}}"#,
    );

    let output = spirolo().arg("check").arg(&root).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let notes: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains("is out of range"))
        .collect();
    assert_eq!(
        notes,
        [
            " note   reports/mutation/mutation.json: the location of mutant `0` of file \
             `src/add.ts` is out of range: start 1:9 is past the end of line 1"
        ],
        "{stdout}"
    );
}

/// The tests `t0` and `t1`, as `(id, name)`.
const T0_AND_T1: [(&str, &str); 2] = [("t0", "add adds two numbers"), ("t1", "add handles zero")];

/// A mutation report that defines `tests`, each an `(id, name)`, and holds one killed
/// `ArithmeticOperator` mutant per entry of `killers`, each entry being its `killedBy`.
/// An id outside `tests` is damage put there for the test: a report whose `testFiles` lost
/// a definition.
fn killed_by_report(tests: &[(&str, &str)], killers: &[&[&str]]) -> String {
    let tests: Vec<Value> = tests
        .iter()
        .map(|(id, name)| serde_json::json!({"id": id, "name": name}))
        .collect();
    let mutants: Vec<Value> = killers
        .iter()
        .enumerate()
        .map(|(id, killed_by)| {
            serde_json::json!({
                "id": id.to_string(),
                "mutatorName": "ArithmeticOperator",
                "location": {"start": {"line": 1, "column": 30}, "end": {"line": 1, "column": 35}},
                "status": "Killed",
                "coveredBy": killed_by,
                "killedBy": killed_by,
            })
        })
        .collect();
    serde_json::json!({
        "schemaVersion": "1.0",
        "config": {"disableBail": true},
        "files": {"src/add.ts": {
            "source": "export const add = (a, b) => a + b\n",
            "mutants": mutants,
        }},
        "testFiles": {"src/add.test.ts": {"tests": tests}},
    })
    .to_string()
}

/// A project that holds only the given mutation reports, each a `(path, contents)`.
fn project_of_reports(name: &str, reports: &[(&str, String)]) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    for (path, contents) in reports {
        write(&root, path, contents);
    }
    root
}

/// A project whose one mutation report defines `t0` and `t1`; see [`killed_by_report`].
fn killed_by_project(name: &str, killers: &[&[&str]]) -> PathBuf {
    let report = killed_by_report(&T0_AND_T1, killers);
    project_of_reports(name, &[("reports/mutation/mutation.json", report)])
}

/// The messages of the `redundant-test` rows `check` gives for a project.
fn redundant_messages(root: &Path) -> Vec<String> {
    let output = spirolo()
        .args([
            "check",
            "--rule",
            "redundant-test",
            "--all",
            "--format",
            "json",
        ])
        .arg(root)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["message"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_mutant_killed_only_by_tests_the_report_does_not_define_gives_no_finding() {
    let root = killed_by_project("mutation-killers-unknown", &[&["gone-1", "gone-2"]]);

    assert_eq!(redundant_messages(&root), Vec::<String>::new());
}

#[test]
fn a_test_that_shares_its_kills_only_with_an_undefined_test_gives_no_finding() {
    let root = killed_by_project("mutation-killers-one-known", &[&["gone-1", "t0"]]);

    assert_eq!(redundant_messages(&root), Vec::<String>::new());
}

#[test]
fn a_group_counts_only_the_tests_the_report_defines() {
    let root = killed_by_project("mutation-killers-two-known", &[&["gone-1", "t0", "t1"]]);

    assert_eq!(
        redundant_messages(&root),
        ["add adds two numbers kills the same 1 mutant as 1 other test"]
    );
}

/// Test ids are local to a report, so two packages' reports share them.
#[test]
fn a_test_only_another_report_defines_joins_no_group() {
    let root = project_of_reports(
        "mutation-killers-other-report",
        &[
            (
                "packages/a/reports/mutation/mutation.json",
                killed_by_report(&T0_AND_T1, &[]),
            ),
            (
                "packages/b/reports/mutation/mutation.json",
                killed_by_report(&T0_AND_T1[..1], &[&["t0", "t1"]]),
            ),
        ],
    );

    assert_eq!(redundant_messages(&root), Vec::<String>::new());
}

/// A report damaged for the test: it defines `t0` twice.
#[test]
fn the_first_definition_of_an_id_defined_twice_stands_for_it() {
    let tests = [T0_AND_T1[0], T0_AND_T1[1], ("t0", "sub takes one from two")];
    let report = killed_by_report(&tests, &[&["t0", "t1"]]);
    let root = project_of_reports(
        "mutation-killers-defined-twice",
        &[("reports/mutation/mutation.json", report)],
    );

    assert_eq!(
        redundant_messages(&root),
        ["add adds two numbers kills the same 1 mutant as 1 other test"]
    );
}

#[test]
fn the_test_ids_a_report_does_not_define_are_one_note_in_the_check_view() {
    let root = killed_by_project(
        "mutation-killers-note",
        &[&["gone-1", "t0"], &["gone-1", "gone-2"]],
    );

    let output = spirolo().arg("check").arg(&root).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let notes: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains("gone-1"))
        .collect();
    assert_eq!(
        notes,
        [
            " note   reports/mutation/mutation.json: redundant-test leaves out the test ids \
             `killedBy` names and no readable test definition carries: `gone-1`, `gone-2`"
        ],
        "{stdout}"
    );
}
