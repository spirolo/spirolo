//! `spirolo check`, `audit` and `gate` end to end: what a user (and an agent) gets from the
//! binary when the finding pipeline runs `weak-assertion` over a fixture project.
//!
//! Seam 2 of the PRD's testing decisions: a small fixture with at least one true finding
//! and one near-miss that must not fire, driven through the real binary with `assert_cmd`,
//! its human and JSON views snapshotted with `insta`. The rule's own branches are covered
//! on hand-built models in `spirolo-rules`; here we prove the wiring — config, model, rules,
//! report and exit codes — is whole.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use predicates::prelude::*;

#[path = "support/policy.rs"]
mod policy_support;

#[allow(dead_code)]
#[path = "support/status.rs"]
mod status_support;

#[path = "support/command.rs"]
mod command_support;
use command_support::spirolo;

/// A fresh project directory under the target tree, named after the test that asked for it.
fn project(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(path.join("src")).unwrap();
    policy_support::info(&path);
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

/// A fixture with two weak tests (`toBeTruthy`/`toBeDefined` and `not.toBeNull`), one
/// strong test (`toBe`), and a fourth test that asserts nothing — the near-misses that must
/// not fire.
fn weak_and_strong(name: &str) -> PathBuf {
    let root = project(name);
    write(
        &root,
        "src/widget.test.ts",
        "import { describe, it, expect } from 'vitest'\n\
         describe('widget', () => {\n\
         \x20 it('exists', () => {\n\
         \x20   expect(widget()).toBeTruthy()\n\
         \x20   expect(widget()).toBeDefined()\n\
         \x20 })\n\
         \x20 it('is not null', () => {\n\
         \x20   expect(widget()).not.toBeNull()\n\
         \x20 })\n\
         \x20 it('has a real value', () => {\n\
         \x20   expect(sum(1, 2)).toBe(3)\n\
         \x20 })\n\
         \x20 it('asserts nothing', () => {})\n\
         })\n",
    );
    root
}

/// A rule a severity override can make gate. A DROPPED rule never gates whatever the config
/// asks, so a test about the override's mechanics must not ride on a rule whose visit may still
/// drop it (weak-assertion's did, #501): `dead-skip`'s visit is closed and it is not DROPPED.
const GATING_RULE: &str = "dead-skip";

/// A project with two unconditional, untracked skips: two `GATING_RULE` findings.
fn untracked_skips(name: &str) -> PathBuf {
    assert_ne!(
        spirolo_rules::status::status(GATING_RULE).verdict,
        spirolo_rules::status::Verdict::Dropped,
        "{GATING_RULE} is DROPPED, so no override can gate it: pick another rule for this test"
    );
    let root = project(name);
    write(
        &root,
        "src/widget.test.ts",
        "import { it, expect } from 'vitest'\n\
         it.skip('exists', () => { expect(sum(1, 2)).toBe(3) })\n\
         it.skip('is not null', () => { expect(sum(1, 2)).toBe(3) })\n\
         it('has a real value', () => { expect(sum(1, 2)).toBe(3) })\n",
    );
    root
}

/// Replace the trailing `· <n>ms` timing of the summary line with `· <t>`, so a human-view
/// snapshot does not depend on the wall clock.
fn redact_timing(stdout: &str) -> String {
    let Some((first, rest)) = stdout.split_once('\n') else {
        return stdout.to_owned();
    };
    let redacted_first = match first.rsplit_once("· ") {
        Some((head, _timing)) => format!("{head}· <t>"),
        None => first.to_owned(),
    };
    format!("{redacted_first}\n{rest}")
}

// -------------------------------------------------------------------- the two weak tests

#[test]
fn check_reports_exactly_the_two_weak_tests_and_names_the_matchers() {
    let root = weak_and_strong("two-weak");

    spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .assert()
        .success()
        .stdout(
            // Both weak tests, by their line, naming the value-less matchers.
            predicate::str::contains(
                ":3 test \"exists\" asserts only value-less matchers (toBeDefined, toBeTruthy)",
            )
            .and(predicate::str::contains(
                ":7 test \"is not null\" asserts only value-less matchers (not.toBeNull)",
            ))
            // The strong test and the assertion-less one never appear.
            .and(predicate::str::contains("has a real value").not())
            .and(predicate::str::contains("asserts nothing").not()),
        );
}

#[test]
fn the_human_view_is_stable() {
    let root = weak_and_strong("human-snapshot");

    let output = spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();

    // The summary line carries a clock (`· 8ms`); redact the trailing timing so the
    // snapshot is stable. The timing is the last dot-separated field of the first line.
    let redacted = status_support::redact_heading_status(&redact_timing(&stdout));
    insta::assert_snapshot!("check_human_weak_assertion", redacted);
}

// ------------------------------------------------------------------------- the ratio row

#[test]
fn the_ratio_row_reports_above_the_ceiling_and_is_ok_below() {
    let root = weak_and_strong("ratio-above");

    // Default 6 % ceiling: three of four assertions value-less is well above it.
    spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "project 3 of 4 assertions carry no value (75.0%, ceiling 6.0%)",
        ));

    // A ceiling above the measured ratio silences the row; the rule then has only its
    // per-test findings, and the whole run is still `info`, never `ok`.
    write(
        &root,
        ".spirolorc.jsonc",
        "{ \"rules\": { \"weak-assertion\": { \"maxRatio\": 0.9, \"severity\": \"info\" } } }\n",
    );
    spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .assert()
        .success()
        .stdout(
            predicate::str::contains("carry no value")
                .not()
                .and(predicate::str::contains("value-less matchers")),
        );
}

// -------------------------------------------------------------------------- json + agent

#[test]
fn json_adds_findings_and_keeps_the_schema_version() {
    let root = weak_and_strong("json-findings");

    let output = spirolo()
        .args(["check", "--all", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["schema_version"],
        serde_json::json!(spirolo_report::SCHEMA_VERSION),
        "check emits the same schema version as list; adding findings bumps nothing"
    );
    let findings = json["findings"].as_array().unwrap();
    // Two weak tests plus the one project-wide ratio row.
    assert_eq!(findings.len(), 3);
    assert!(findings.iter().all(|f| f["rule"] == "weak-assertion"));
    // The first finding is the model's own JSON with a `findings` key beside the tables.
    assert!(
        json["test_cases"].is_array(),
        "the model's tables are still present"
    );
}

#[test]
fn a_finding_anchored_at_a_test_carries_its_title_path_and_the_ratio_row_none() {
    let root = weak_and_strong("title-path-json");

    let output = spirolo()
        .args(["check", "--all", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let findings = json["findings"].as_array().unwrap();

    // The title path is the suite path then the title, as `spirolo list` names the test case.
    let per_test: Vec<&serde_json::Value> = findings.iter().filter(|f| f["file"] != "").collect();
    assert_eq!(per_test.len(), 2);
    assert_eq!(
        per_test[0]["test"],
        serde_json::json!({ "suite_path": ["widget"], "title": "exists" })
    );
    assert_eq!(
        per_test[1]["test"],
        serde_json::json!({ "suite_path": ["widget"], "title": "is not null" })
    );
    // The project-wide ratio row is anchored at no test: the key is absent, not null.
    let ratio = findings.iter().find(|f| f["file"] == "").unwrap();
    assert!(ratio.get("test").is_none(), "{ratio}");
}

#[test]
fn the_findings_json_is_stable() {
    let root = weak_and_strong("json-snapshot");

    let output = spirolo()
        .args(["check", "--all", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    // The findings array alone: it carries no clock, so it snapshots without redaction.
    insta::assert_json_snapshot!(
        "check_json_findings",
        status_support::redact_status(&json["findings"])
    );
}

#[test]
fn two_runs_produce_byte_equal_json() {
    let root = weak_and_strong("byte-equal");

    let first = spirolo()
        .args(["check", "--all", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();
    let second = spirolo()
        .args(["check", "--all", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(
        first.stdout, second.stdout,
        "JSON is byte-identical across runs"
    );
}

/// `weak_and_strong` plus a config that gates and a file no reader can read, so `gates` and
/// `diagnostics` have rows too.
fn every_kept_table(name: &str) -> PathBuf {
    let root = weak_and_strong(name);
    write(
        &root,
        "vitest.config.ts",
        "import { defineConfig } from 'vitest/config'\n\
         export default defineConfig({ test: { allowOnly: false } })\n",
    );
    write(&root, "src/broken.ts", "export const = = 1\n");
    root
}

/// The top-level entries of a JSON document `check` printed, as the bytes it printed: the key,
/// and its lines without the comma that depends on what follows.
fn top_level_entries(stdout: &[u8]) -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in std::str::from_utf8(stdout).unwrap().lines() {
        if let Some(key) = line
            .strip_prefix("  \"")
            .and_then(|rest| rest.split_once('"'))
        {
            entries.push((key.0.to_owned(), String::new()));
        }
        if line == "{" || line == "}" {
            continue;
        }
        let text = &mut entries.last_mut().unwrap().1;
        text.push_str(line);
        text.push('\n');
    }
    for (_, text) in &mut entries {
        let end = text.trim_end_matches([',', '\n']).len();
        text.truncate(end);
    }
    entries
}

/// Run `check --format json` over `root` with and without `--findings-only`, assert that the
/// short document is the whole one's four kept entries, byte for byte, and that nothing else
/// about the run differs; return the short document and the exit code.
fn findings_only(root: &Path, args: &[&str]) -> (serde_json::Value, Option<i32>) {
    let run = |extra: &[&str]| {
        spirolo()
            .args(["check", "--format", "json"])
            .args(args)
            .args(extra)
            .arg(root)
            .output()
            .unwrap()
    };
    let full = run(&[]);
    let short = run(&["--findings-only"]);
    assert_eq!(
        String::from_utf8_lossy(&short.stderr),
        String::from_utf8_lossy(&full.stderr)
    );
    assert_eq!(short.status.code(), full.status.code());

    let kept: Vec<(String, String)> = top_level_entries(&full.stdout)
        .into_iter()
        .filter(|(key, _)| {
            ["diagnostics", "findings", "gates", "schema_version"].contains(&key.as_str())
        })
        .collect();
    assert_eq!(top_level_entries(&short.stdout), kept);
    (
        serde_json::from_slice(&short.stdout).unwrap(),
        short.status.code(),
    )
}

#[test]
fn findings_only_json_drops_the_model_tables_and_keeps_every_other_byte() {
    let root = every_kept_table("findings-only-json");

    let (json, code) = findings_only(&root, &["--all"]);

    assert_eq!(code, Some(0));
    for table in ["findings", "diagnostics", "gates"] {
        assert!(
            !json[table].as_array().unwrap().is_empty(),
            "the fixture gives {table} a row"
        );
    }
}

#[test]
fn findings_only_json_against_a_baseline_holds_what_rose_and_still_fails_the_build() {
    let root = untracked_skips("findings-only-baseline");
    amend_config(
        &root,
        &serde_json::json!({ GATING_RULE: { "severity": "warn" } }),
        &serde_json::json!({}),
    );
    spirolo().arg("ratchet").arg(&root).assert().success();
    write(
        &root,
        "src/new.test.ts",
        "import { it, expect } from 'vitest'\n\
         it.skip('is new', () => { expect(sum(1, 2)).toBe(3) })\n",
    );

    let (json, code) = findings_only(&root, &["--rule", GATING_RULE]);

    assert_eq!(code, Some(1));
    let files: Vec<&serde_json::Value> = json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| &finding["file"])
        .collect();
    assert_eq!(files, ["src/new.test.ts"]);
}

#[test]
fn findings_only_without_the_json_format_is_an_error_that_names_it() {
    // No project is there, so the message also shows that the options are checked first.
    let root = weak_and_strong("findings-only-format").join("missing");

    for format in [
        &[][..],
        &["--agent"],
        &["--format", "human"],
        &["--format", "sarif"],
        &["--format", "agent"],
        &["--format", "markdown"],
        &["--format", "github-annotations"],
    ] {
        for command in ["check", "audit", "gate", "hygiene", "flake"] {
            spirolo()
                .args([command, "--findings-only"])
                .args(format)
                .arg(&root)
                .assert()
                .code(2)
                .stdout("")
                .stderr(format!(
                    "spirolo {command}: --findings-only needs --format json\n"
                ));
        }
    }
}

#[test]
fn the_agent_view_is_findings_and_explain_only() {
    let root = weak_and_strong("agent-view");

    let status = status_support::rule_status("weak-assertion");
    spirolo()
        .args(["check", "--all", "--agent"])
        .arg(&root)
        .assert()
        .success()
        .stdout(
            // Each finding is a line, its explain the next; no summary line, no `ok` rows.
            predicate::str::contains(format!(
                "weak-assertion\t{status}\tinfo\tsrc/widget.test.ts:3"
            ))
            .and(predicate::str::contains("\texplain\tThe test \"exists\""))
            .and(predicate::str::contains("Do not delete the assertions"))
            .and(predicate::str::contains("files ·").not())
            .and(predicate::str::contains(" ok   ").not()),
        );
}

// --------------------------------------------------------------------------------- sarif

#[test]
fn sarif_emits_a_valid_2_1_document_with_the_findings_as_results() {
    let root = weak_and_strong("sarif-findings");

    let output = spirolo()
        .args(["check", "--all", "--format", "sarif"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(output.status.success());

    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(doc["version"], "2.1.0");
    assert_eq!(doc["runs"][0]["tool"]["driver"]["name"], "spirolo");

    // Two weak tests plus the project-wide ratio row: three results, all weak-assertion.
    let results = doc["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|r| r["ruleId"] == "weak-assertion"));
    // Info maps to `note`.
    assert!(results.iter().all(|r| r["level"] == "note"));

    // One rules entry, its first finding's explain as help text. The first finding is the
    // project row (no file sorts first), whose explain points at value-carrying matchers.
    let rules = doc["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["id"], "weak-assertion");
    assert!(rules[0]["help"]["text"]
        .as_str()
        .unwrap()
        .contains("assert the produced value"));

    // No fingerprints of our own: the upload action computes them.
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("Fingerprints"), "no fingerprints: {text}");
}

#[test]
fn sarif_carries_the_title_path_in_the_result_properties() {
    let root = weak_and_strong("title-path-sarif");

    let output = spirolo()
        .args(["check", "--all", "--format", "sarif"])
        .arg(&root)
        .output()
        .unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let results = doc["runs"][0]["results"].as_array().unwrap();

    // The same object the JSON surface gives, under `properties.test`.
    let tests: Vec<&serde_json::Value> = results
        .iter()
        .filter_map(|r| r["properties"].get("test"))
        .collect();
    assert_eq!(
        tests,
        [
            &serde_json::json!({ "suite_path": ["widget"], "title": "exists" }),
            &serde_json::json!({ "suite_path": ["widget"], "title": "is not null" }),
        ]
    );
    // The file-less ratio row carries no title path, only its rule status.
    let ratio = results
        .iter()
        .find(|r| r["locations"].as_array().unwrap().is_empty())
        .unwrap();
    assert_eq!(
        ratio["properties"],
        serde_json::json!({ "ruleStatus": status_support::rule_status("weak-assertion") }),
        "{ratio}"
    );
}

#[test]
fn two_runs_produce_byte_equal_sarif() {
    let root = weak_and_strong("sarif-byte-equal");

    let first = spirolo()
        .args(["check", "--all", "--format", "sarif"])
        .arg(&root)
        .output()
        .unwrap();
    let second = spirolo()
        .args(["check", "--all", "--format", "sarif"])
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(
        first.stdout, second.stdout,
        "SARIF is byte-identical across runs"
    );
}

#[test]
fn the_sarif_view_is_stable() {
    let root = weak_and_strong("sarif-snapshot");

    let output = spirolo()
        .args(["check", "--all", "--format", "sarif"])
        .arg(&root)
        .output()
        .unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    // The version string is the crate's; redact it so the snapshot does not churn on a bump.
    let mut doc = doc;
    doc["runs"][0]["tool"]["driver"]["version"] = serde_json::json!("<version>");
    // The result's primary location carries the test file's real path under CARGO_TARGET_TMPDIR
    // only in `uri`, which is repo-relative here, so no redaction is needed beyond version.
    insta::assert_json_snapshot!("check_sarif", status_support::redact_status(&doc));
}

#[test]
fn the_human_view_prints_ok_rows_for_silent_rules() {
    let root = project("all-strong");
    write(
        &root,
        "src/ok.test.ts",
        "import { it, expect } from 'vitest'\n\
         it('has a value', () => { expect(sum(1, 2)).toBe(3) })\n",
    );

    spirolo().args(["check", "--all"]).arg(&root).assert().success().stdout(
        predicate::str::contains("✓ 16 rules found nothing: handler-drift, generator-walk, absence-anchor, weak-assertion").and(predicate::str::contains(
            "0 findings in 0 of 16 rules · 0 warn · 0 error · exit 0",
        )),
    );
}

// ------------------------------------------------------------------- rule and family select

#[test]
fn rule_selects_the_named_rule_and_family_commands_select_their_family() {
    let root = weak_and_strong("select");

    // `--rule weak-assertion` runs it.
    spirolo()
        .args(["check", "--all", "--rule", "weak-assertion"])
        .arg(&root)
        .assert()
        .success()
        .stdout(predicate::str::contains("value-less matchers"));

    // `audit` runs the audit family, which weak-assertion is in.
    spirolo()
        .args(["audit", "--all"])
        .arg(&root)
        .assert()
        .success()
        .stdout(predicate::str::contains("value-less matchers"));

    // `gate` runs the gate family (fail-closed-setup, gate-truth and dead-skip); this fixture
    // has no skips and no runner config, so no findings and a clean exit — but weak-assertion,
    // an audit rule, never runs under `gate`.
    spirolo()
        .args(["gate", "--all"])
        .arg(&root)
        .assert()
        .success()
        .stdout(predicate::str::contains("value-less matchers").not().and(
            predicate::str::contains(
                "✓ 3 rules found nothing: fail-closed-setup, gate-truth, dead-skip",
            ),
        ));
}

#[test]
fn an_unknown_rule_name_exits_two() {
    let root = weak_and_strong("unknown-rule");

    spirolo()
        .args(["check", "--all", "--rule", "no-such-rule"])
        .arg(&root)
        .assert()
        .code(2)
        .stderr(
            predicate::str::contains("no such rule").and(predicate::str::contains("no-such-rule")),
        );
}

// ------------------------------------------------------------------------------ config path

#[test]
fn config_outside_the_root_is_honoured() {
    let root = untracked_skips("config-external");
    // The config lives beside, not inside, the project — a pinned corpus clone is checked
    // without writing into it.
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("config-external-side");
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("external.jsonc");
    std::fs::write(
        &config,
        format!("{{ \"rules\": {{ \"{GATING_RULE}\": \"error\" }} }}\n"),
    )
    .unwrap();

    // The severity override reaches the rule: an error-severity finding fails the build.
    spirolo()
        .args(["check", "--all", "--config"])
        .arg(&config)
        .arg(&root)
        .assert()
        .code(1)
        .stdout(predicate::str::contains(
            "skip \"exists\" has no linked issue",
        ));
}

#[test]
fn a_config_path_that_does_not_exist_is_an_error() {
    let root = weak_and_strong("config-missing");

    spirolo()
        .args(["check", "--all", "--config", "no-such-config.jsonc"])
        .arg(&root)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("does not exist"));
}

#[test]
fn a_malformed_config_is_a_diagnostic_not_an_abort() {
    let root = weak_and_strong("config-malformed");
    write(&root, ".spirolorc.jsonc", "{ \"rules\": { not valid\n");

    // The run still produces its findings (a diagnostic, not an abort) but exits 2 because
    // the config could not be read.
    spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .assert()
        .code(2)
        .stdout(predicate::str::contains("value-less matchers"));
}

/// Rewrite the fixture's `.spirolorc.jsonc` with `rules` merged into its `rules` block and
/// `top` merged into its top level.
fn amend_config(root: &Path, rules: &serde_json::Value, top: &serde_json::Value) {
    let path = root.join(".spirolorc.jsonc");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for (name, value) in rules.as_object().unwrap() {
        config["rules"][name] = value.clone();
    }
    for (name, value) in top.as_object().unwrap() {
        config[name] = value.clone();
    }
    std::fs::write(path, config.to_string()).unwrap();
}

#[test]
fn a_config_entry_spirolo_ignores_is_a_note_in_the_human_view() {
    let root = untracked_skips("config-ignored-human");
    amend_config(
        &root,
        &serde_json::json!({ "weak-assertions": "warn", GATING_RULE: "warning" }),
        &serde_json::json!({}),
    );

    let output = spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let notes: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains(".spirolorc.jsonc: rules."))
        .collect();
    assert_eq!(
        notes,
        [
            format!(
                " note   .spirolorc.jsonc: rules.\"{GATING_RULE}\" is \"warning\", not error, warn \
                 or info; the rule keeps its default"
            ),
            " note   .spirolorc.jsonc: rules.\"weak-assertions\" names no rule; it was ignored"
                .to_owned(),
        ],
        "{stdout}"
    );
}

#[test]
fn each_ignored_config_entry_is_one_json_diagnostic_and_the_exit_code_holds() {
    let root = untracked_skips("config-ignored-json");
    // The skips gate, so the exit code compared below is 1, not the trivial 0.
    amend_config(
        &root,
        &serde_json::json!({ GATING_RULE: "error" }),
        &serde_json::json!({}),
    );
    let check = |root: &Path| {
        let output = spirolo()
            .args(["check", "--all", "--format", "json"])
            .arg(root)
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), json)
    };
    let (code_before, before) = check(&root);
    assert_eq!(code_before, Some(1));

    // One entry of each kind the reader ignores, none of which changes what the run does.
    amend_config(
        &root,
        &serde_json::json!({
            "weak-assertions": "warn",
            "handler-drift": "warning",
            GATING_RULE: { "severity": "error", "maxratio": 0.1 },
            "gate-truth": true,
            "duplicate-test": { "severity": "info", "maxRatio": "0.1" },
        }),
        &serde_json::json!({
            "dataLayers": [],
            "inputs": { "coverage": "lcov.info" },
            "handlers": "src/mocks/**",
            "claims": ["docs/A.md", 7],
            "env": { "PORT": 8080 },
        }),
    );
    let (code_after, after) = check(&root);

    assert_eq!(
        code_after, code_before,
        "ignored entries change no exit code"
    );
    assert_eq!(after["findings"], before["findings"]);
    let ignored: Vec<&str> = after["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "spirolorc_ignored")
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    let paths = [
        "rules.\"weak-assertions\" ",
        "rules.\"handler-drift\" ",
        "rules.\"dead-skip\".maxratio ",
        "rules.\"gate-truth\" ",
        "rules.\"duplicate-test\".maxRatio ",
        "dataLayers ",
        "inputs.coverage ",
        "handlers ",
        "claims[1] ",
        "env.PORT ",
    ];
    assert_eq!(ignored.len(), paths.len(), "{ignored:#?}");
    for path in paths {
        assert_eq!(
            ignored
                .iter()
                .filter(|message| message.contains(path))
                .count(),
            1,
            "one diagnostic names {path}: {ignored:#?}"
        );
    }
}

#[test]
fn the_handlers_globs_name_the_files_check_reads_handlers_from() {
    let root = project("config-handlers");
    // An MSW handler outside a `mocks` or `msw` directory: only a glob makes it a handler.
    write(
        &root,
        "src/api/handlers.ts",
        "import { http, HttpResponse } from 'msw'\n\
         export const handlers = [http.get('/v1/users', () => HttpResponse.json([]))]\n",
    );
    let handler_files = |json: &serde_json::Value| -> Vec<String> {
        json["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["rule"] == "handler-drift")
            .map(|f| f["file"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(handler_files(&check_json(&root).1), Vec::<String>::new());

    write(
        &root,
        ".spirolorc.jsonc",
        "{ \"handlers\": [\"src/api/**\"] }\n",
    );
    assert_eq!(handler_files(&check_json(&root).1), ["src/api/handlers.ts"]);
}

#[test]
fn a_handlers_glob_that_does_not_compile_names_the_config_it_came_from() {
    let root = project("config-handlers-invalid");
    // A `--config` file whose name is not the default, so the diagnostic names the file read.
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("config-handlers-invalid-side");
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("external.jsonc");
    std::fs::write(&config, "{ \"handlers\": [\"src/[api\"] }\n").unwrap();

    // A glob that does not compile is a diagnostic: the run goes on and exits as a clean one.
    let (code, json) = check_json_with(&root, &["--config".as_ref(), config.as_os_str()]);
    assert_eq!(code, Some(0), "{json:#}");
    let invalid: Vec<&serde_json::Value> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "glob_invalid")
        .collect();
    assert_eq!(invalid.len(), 1, "{json:#}");
    assert_eq!(invalid[0]["file"], "external.jsonc");
    assert!(
        invalid[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("ignoring handler glob \"src/[api\""),
        "{json:#}"
    );
}

// --------------------------------------------------------------------------- deep nesting

/// The bracket depth past which a file is skipped with `nesting_too_deep` (#103).
const NESTING_LIMIT: usize = 1_000;

/// A nesting deeper than the build's stack holds, were the file parsed.
const PAST_THE_STACK: usize = 1_000_000;

/// `head` followed by an array literal nested `depth` deep.
fn nested(head: &str, depth: usize) -> String {
    format!("{head}{}1{}\n", "[".repeat(depth), "]".repeat(depth))
}

/// The files the `nesting_too_deep` diagnostics of `json` name, sorted.
fn skipped_files(json: &serde_json::Value) -> Vec<&str> {
    let mut files: Vec<&str> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "nesting_too_deep")
        .map(|d| d["file"].as_str().unwrap())
        .collect();
    files.sort_unstable();
    files
}

/// The JSON report of `spirolo check --all` on `root`, with the exit code.
fn check_json(root: &Path) -> (Option<i32>, serde_json::Value) {
    check_json_with(root, &[])
}

/// [`check_json`] with `args` before the root, such as `--config <path>`.
fn check_json_with(root: &Path, args: &[&OsStr]) -> (Option<i32>, serde_json::Value) {
    let output = spirolo()
        .args(["check", "--all", "--format", "json"])
        .args(args)
        .arg(root)
        .output()
        .unwrap();
    let json = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "no JSON report ({error}), status {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output.status.code(), json)
}

/// The findings of `json` outside the files written by a deep-nesting test.
fn findings_outside_deep_files(json: &serde_json::Value) -> Vec<serde_json::Value> {
    json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| !finding["file"].as_str().unwrap().starts_with("src/deep/"))
        .cloned()
        .collect()
}

#[test]
fn the_deepest_nesting_supported_finishes_and_leaves_other_findings_unchanged() {
    let root = weak_and_strong("deepest-nesting-supported");
    let (code_before, before) = check_json(&root);

    // Brackets up to the limit, and a suite of describes that reaches it with its test.
    let levels = (NESTING_LIMIT - 2) / 2;
    write(
        &root,
        "src/deep/arrays.ts",
        &nested("export const a = ", NESTING_LIMIT),
    );
    write(
        &root,
        "src/deep/suites.test.ts",
        &format!(
            "import {{ describe, it }} from 'vitest'\n{}it('t', () => {{}})\n{}",
            "describe('d', () => {\n".repeat(levels),
            "})\n".repeat(levels)
        ),
    );
    // Chains that open no bracket: 100,000 links each.
    let links = 100_000;
    write(
        &root,
        "src/deep/arrows.ts",
        &format!("export const f = {}1;\n", "() => ".repeat(links)),
    );
    write(
        &root,
        "src/deep/sum.ts",
        &format!("export const s = 1{};\n", "+1".repeat(links)),
    );
    let (code_after, after) = check_json(&root);

    assert_eq!(code_after, code_before);
    assert_eq!(
        findings_outside_deep_files(&after),
        before["findings"].as_array().unwrap().clone()
    );
    assert!(
        skipped_files(&after).is_empty(),
        "{:#?}",
        after["diagnostics"]
    );
}

#[test]
fn a_file_nested_past_the_limit_is_one_diagnostic_and_other_findings_hold() {
    let root = weak_and_strong("nested-past-the-limit");
    let (code_before, before) = check_json(&root);

    write(
        &root,
        "src/deep/over.ts",
        &nested("export const a = ", NESTING_LIMIT + 1),
    );
    write(
        &root,
        "src/deep/far.ts",
        &nested("export const a = ", PAST_THE_STACK),
    );
    let (code_after, after) = check_json(&root);

    assert_eq!(code_after, code_before);
    assert_eq!(
        findings_outside_deep_files(&after),
        before["findings"].as_array().unwrap().clone()
    );
    assert_eq!(
        skipped_files(&after),
        ["src/deep/far.ts", "src/deep/over.ts"]
    );
}

#[test]
fn a_file_nested_past_the_limit_is_named_once_among_the_unread_files_of_the_human_view() {
    let root = weak_and_strong("nested-past-the-limit-human");
    write(
        &root,
        "src/deep/over.ts",
        &nested("export const a = ", NESTING_LIMIT + 1),
    );

    let output = spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let rows: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains("src/deep/over.ts"))
        .collect();
    assert_eq!(
        rows,
        ["  src/deep/over.ts: brackets nest deeper than 1000; the file was not parsed"],
        "{stdout}"
    );
}

#[test]
fn a_snapshot_beside_a_file_nested_past_the_limit_is_one_unparsed_sibling_finding() {
    let root = project("snapshot-beside-a-nested-file");
    write(
        &root,
        "package.json",
        "{ \"name\": \"deep\", \"devDependencies\": { \"vitest\": \"^3.0.0\" } }\n",
    );
    write(
        &root,
        "src/deep.test.ts",
        &nested(
            "import { it, expect } from 'vitest'\n\
             it('a', () => { expect(1).toMatchSnapshot() })\n\
             it('b', () => { expect(2).toMatchSnapshot() })\n\
             export const a = ",
            NESTING_LIMIT + 1,
        ),
    );
    write(
        &root,
        "src/__snapshots__/deep.test.ts.snap",
        "// Vitest Snapshot v1\n\nexports[`a 1`] = `1`;\n\nexports[`b 1`] = `2`;\n",
    );

    let (_, json) = check_json(&root);

    let kinds: Vec<&str> = json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["rule"] == "stale-snapshot")
        .map(|finding| finding["evidence"][0]["value"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["unparsed-sibling"], "{:#?}", json["findings"]);
}

#[test]
fn a_snapshot_beside_a_file_nested_deep_without_brackets_reads_its_imported_calls() {
    let root = project("snapshot-beside-a-deep-chain");
    write(
        &root,
        "package.json",
        "{ \"name\": \"deep\", \"devDependencies\": { \"vitest\": \"^3.0.0\" } }\n",
    );
    // 100,000 arrows open few brackets at once, so the model parses the file.
    write(
        &root,
        "src/deep.test.ts",
        &format!(
            "import {{ it, expect }} from 'vitest'\n\
             import {{ sharedTests }} from './shared'\n\
             it('a', () => {{ expect(1).toMatchSnapshot() }})\n\
             sharedTests()\n\
             export const f = {}1\n",
            "() => ".repeat(100_000)
        ),
    );
    write(
        &root,
        "src/__snapshots__/deep.test.ts.snap",
        "// Vitest Snapshot v1\n\nexports[`a 1`] = `1`;\n\nexports[`b 1`] = `2`;\n",
    );

    let (_, json) = check_json(&root);

    assert!(
        skipped_files(&json).is_empty(),
        "{:#?}",
        json["diagnostics"]
    );
    // `b` may come from the imported call, which only the read of the deep file can name.
    let rows: Vec<&serde_json::Value> = json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["rule"] == "stale-snapshot")
        .collect();
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert_eq!(rows[0]["outcome"], "could_not_decide", "{rows:#?}");
    assert!(
        rows[0]["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|evidence| evidence["value"] == "sharedTests"),
        "{rows:#?}"
    );
}

#[test]
fn a_source_every_reader_finds_nested_past_the_stack_does_not_abort_the_run() {
    let root = project("nested-for-every-reader");
    let deep = nested("export default ", PAST_THE_STACK);
    write(
        &root,
        "package.json",
        "{ \"name\": \"deep\", \"scripts\": { \"test\": \"node scripts/test.js\", \"typecheck\": \"tsc\" },\n\
           \"devDependencies\": { \"vitest\": \"^3.0.0\", \"cypress\": \"^14.0.0\" } }\n",
    );
    // A test wrapper the command reader reads, and one a workflow runs.
    write(&root, "scripts/test.js", &deep);
    write(&root, "scripts/ci.js", &deep);
    write(
        &root,
        ".github/workflows/ci.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: node scripts/ci.js\n",
    );
    // A preset the config inherits through mergeConfig, and a setup file it names.
    write(
        &root,
        "vitest.config.ts",
        "import { defineConfig, mergeConfig } from 'vitest/config'\n\
         import preset from './preset'\n\
         export default mergeConfig(preset, defineConfig({ test: { setupFiles: ['./setup.ts'] } }))\n",
    );
    write(&root, "preset.ts", &deep);
    write(&root, "setup.ts", &deep);
    write(&root, "cypress.config.ts", &deep);
    write(&root, "tsconfig.json", &nested("", PAST_THE_STACK));
    // A test file with a snapshot beside it.
    write(&root, "src/deep.test.ts", &deep);
    write(
        &root,
        "src/__snapshots__/deep.test.ts.snap",
        "// Vitest Snapshot v1\n\nexports[`t 1`] = `1`;\n",
    );
    write(
        &root,
        "src/ok.test.ts",
        "import { it, expect } from 'vitest'\nit('adds', () => { expect(1 + 1).toBe(2) })\n",
    );

    let (_, json) = check_json(&root);

    assert_eq!(
        skipped_files(&json),
        [
            "cypress.config.ts",
            "preset.ts",
            "scripts/ci.js",
            "scripts/test.js",
            "setup.ts",
            "src/deep.test.ts",
        ]
    );
}

#[test]
fn a_config_a_jest_wrapper_selects_nested_past_the_stack_does_not_abort_the_run() {
    let root = project("nested-config-a-wrapper-selects");
    write(
        &root,
        "package.json",
        "{ \"name\": \"deep\", \"scripts\": { \"test\": \"node scripts/jest-cli.js\" },\n\
           \"devDependencies\": { \"jest\": \"^30.0.0\" } }\n",
    );
    write(
        &root,
        "scripts/jest-cli.js",
        "const { spawn } = require('child_process')\n\
         const yargs = require('yargs')\n\
         const argv = yargs.options({ ci: { type: 'boolean' } }).argv\n\
         function getCommandArgs() {\n\
         \x20 const args = ['jest', '--config', 'jest.deep.config.js']\n\
         \x20 return args\n\
         }\n\
         function main() {\n\
         \x20 const args = getCommandArgs()\n\
         \x20 const jest = spawn('node', args, { stdio: 'inherit' })\n\
         }\n\
         main()\n",
    );
    write(
        &root,
        "jest.deep.config.js",
        &nested("module.exports = ", PAST_THE_STACK),
    );
    write(
        &root,
        "src/ok.test.js",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );

    let (_, json) = check_json(&root);

    assert_eq!(skipped_files(&json), ["jest.deep.config.js"]);
}

#[test]
fn a_helper_a_setup_file_reaches_nested_past_the_stack_does_not_abort_the_run() {
    let root = project("nested-helper-a-setup-file-reaches");
    write(
        &root,
        "package.json",
        "{ \"name\": \"deep\", \"devDependencies\": { \"vitest\": \"^3.0.0\" } }\n",
    );
    write(
        &root,
        "vitest.config.ts",
        "import { defineConfig } from 'vitest/config'\n\
         export default defineConfig({ test: { setupFiles: ['./setup.ts'] } })\n",
    );
    // A console recorder checked by a helper the setup reader follows into its module.
    write(
        &root,
        "setup.ts",
        "import { afterEach } from 'vitest'\n\
         import { check } from './helper'\n\
         const calls = []\n\
         console.error = (...args) => { calls.push(args) }\n\
         afterEach(check)\n",
    );
    write(
        &root,
        "helper.ts",
        &nested("export const check = () => ", PAST_THE_STACK),
    );
    write(
        &root,
        "src/ok.test.ts",
        "import { it, expect } from 'vitest'\nit('adds', () => { expect(1 + 1).toBe(2) })\n",
    );

    let (_, json) = check_json(&root);

    assert_eq!(skipped_files(&json), ["helper.ts"]);
}

// ------------------------------------------------------------------------------- exit codes

#[test]
fn exit_zero_when_there_is_nothing_to_report() {
    let root = project("clean");
    write(
        &root,
        "src/ok.test.ts",
        "import { it, expect } from 'vitest'\n\
         it('has a value', () => { expect(sum(1, 2)).toBe(3) })\n",
    );

    spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .assert()
        .success();
}

#[test]
fn an_info_finding_exits_zero_and_an_error_finding_exits_one() {
    let root = untracked_skips("exit-severity");

    // The fixture explicitly opts into info: findings, but a clean exit.
    spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "skip \"exists\" has no linked issue",
        ));

    // Overridden to `error`: the same finding now fails the build.
    write(
        &root,
        ".spirolorc.jsonc",
        &format!("{{ \"rules\": {{ \"{GATING_RULE}\": \"error\" }} }}\n"),
    );
    spirolo()
        .args(["check", "--all"])
        .arg(&root)
        .assert()
        .code(1);
}

// ----------------------------------------------------------------------- files not read

/// Issue #44's project: a Jest project whose source and test are written with Flow, which
/// the parser does not read, and `broken` more files that are not JavaScript at all.
fn flow_project(name: &str, broken: usize) -> PathBuf {
    let root = project(name);
    write(
        &root,
        "package.json",
        r#"{ "name": "repro", "private": true, "devDependencies": { "jest": "^29.0.0" } }"#,
    );
    write(
        &root,
        "src/add.js",
        "/**\n * @flow\n */\n\
         export type Pair = {| a: number, b: number |};\n\
         export function add(p: Pair): number {\n\
         \x20 return p.a + p.b;\n\
         }\n",
    );
    write(
        &root,
        "src/__tests__/add-test.js",
        "/**\n * @flow\n */\n\
         import { add } from '../add';\n\
         import type { Pair } from '../add';\n\
         test('adds', () => {\n\
         \x20 const p: Pair = { a: 1, b: 2 };\n\
         \x20 expect(add(p)).toBe(3);\n\
         });\n",
    );
    for index in 0..broken {
        write(&root, &format!("src/broken{index}.js"), "const a = ;\n");
    }
    root
}

/// The lines of the human `check` report on `root`, with `args` after `check`.
fn human_lines(root: &Path, args: &[&str]) -> Vec<String> {
    let output = spirolo()
        .arg("check")
        .args(args)
        .arg(root)
        .output()
        .unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_human_view_names_the_files_it_could_not_read_under_the_health_line() {
    // Issue #44: both files fail to parse, and the report read as a clean project.
    let root = flow_project("unread-two", 0);
    let lines = human_lines(&root, &[]);
    assert!(lines[1].starts_with("Health "), "{lines:#?}");
    assert_eq!(
        lines[2..5],
        [
            "! 2 of 2 files could not be read: nothing in them was checked",
            "  src/__tests__/add-test.js:1 Flow is not supported",
            "  src/add.js:1 Flow is not supported",
        ],
        "{lines:#?}"
    );
    assert_eq!(lines[5], "", "{lines:#?}");
}

#[test]
fn a_run_that_read_no_test_file_prints_no_grade_and_says_why() {
    // Two sources are read here, so the run is not empty: only the tests were not read.
    let root = flow_project("unread-no-grade", 0);
    write(&root, "src/fine.js", "export const fine = 1;\n");
    write(&root, "src/more.js", "export const more = 2;\n");
    let lines = human_lines(&root, &[]);
    assert_eq!(
        lines[1..3],
        [
            "Health not graded: no test found in the files that were read",
            "! 2 of 4 files could not be read: nothing in them was checked",
        ],
        "{lines:#?}"
    );
}

#[test]
fn a_helper_read_beside_unread_tests_does_not_bring_the_grade_back() {
    // Jest's default globs collect everything under `__tests__`, so the helper counts as a
    // test file that was read. It holds a hook and no test.
    let root = flow_project("unread-helper", 0);
    write(
        &root,
        "src/__tests__/helpers.js",
        "beforeEach(() => {});\nexport const two = () => 2;\n",
    );
    let lines = human_lines(&root, &[]);
    assert!(lines[0].contains(" 2 test files · 0 tests "), "{lines:#?}");
    assert_eq!(
        lines[1], "Health not graded: no test found in the files that were read",
        "{lines:#?}"
    );
}

#[test]
fn an_unread_test_no_runner_claims_leaves_no_grade_when_a_source_was_read() {
    // Without a readable `package.json` the unread test is not known as a test file.
    let root = flow_project("unread-unclaimed", 0);
    write(&root, "package.json", "{ bad\n");
    write(&root, "src/fine.js", "export const fine = 1;\n");
    let lines = human_lines(&root, &[]);
    assert!(lines[0].contains(" 0 test files "), "{lines:#?}");
    assert_eq!(
        lines[1], "Health not graded: no test found in the files that were read",
        "{lines:#?}"
    );
}

#[test]
fn a_run_that_read_no_file_prints_no_grade_even_when_it_knows_no_test_file() {
    // Without a readable `package.json` no runner is known, so no file counts as a test file.
    let root = flow_project("unread-no-runner", 0);
    write(&root, "package.json", "{ bad\n");
    let lines = human_lines(&root, &[]);
    assert!(lines[0].contains(" 0 test files "), "{lines:#?}");
    assert_eq!(
        lines[1], "Health not graded: no test found in the files that were read",
        "{lines:#?}"
    );
}

#[test]
fn a_grade_that_leaves_files_out_says_how_many_it_covers() {
    // One of the two test files is read, so there is a grade; two of the five files are not.
    let root = flow_project("unread-covers", 0);
    write(&root, "src/fine.js", "export const fine = 1;\n");
    write(&root, "src/more.js", "export const more = 2;\n");
    write(
        &root,
        "src/fine.test.js",
        "import { fine } from './fine';\nit('is one', () => { expect(fine).toBe(1); });\n",
    );
    let lines = human_lines(&root, &[]);
    assert!(
        lines[1].starts_with("Health A (") && lines[1].ends_with(") on 3 of 5 files"),
        "{lines:#?}"
    );
}

#[test]
fn the_human_view_lists_three_unread_files_and_counts_the_rest() {
    let root = flow_project("unread-many", 3);
    write(&root, "src/fine.js", "export const fine = 1;\n");
    let lines = human_lines(&root, &[]);
    assert_eq!(
        lines[2..7],
        [
            "! 5 of 6 files could not be read: nothing in them was checked",
            "  src/__tests__/add-test.js:1 Flow is not supported",
            "  src/add.js:1 Flow is not supported",
            "  src/broken0.js:1 Unexpected token",
            "  and 2 more files (spirolo list shows them)",
        ],
        "{lines:#?}"
    );
}

#[test]
fn one_unread_file_past_the_three_listed_is_counted_in_the_singular() {
    let root = flow_project("unread-four", 2);
    let lines = human_lines(&root, &[]);
    assert_eq!(
        lines[6], "  and 1 more file (spirolo list shows them)",
        "{lines:#?}"
    );
    assert_eq!(lines[7], "", "{lines:#?}");
}

/// The markdown `check` report on `root`, up to its rule table.
fn markdown_opening(root: &Path) -> String {
    let output = spirolo()
        .args(["check", "--format", "markdown"])
        .arg(root)
        .output()
        .unwrap();
    let report = String::from_utf8(output.stdout).unwrap();
    let (opening, _) = report.split_once("## Rule status").unwrap();
    opening.to_owned()
}

#[test]
fn the_markdown_view_says_why_there_is_no_grade_and_names_the_unread_files() {
    let root = flow_project("unread-markdown", 0);
    assert_eq!(
        markdown_opening(&root),
        "# Spirolo\n\n\
         Health not graded: no test found in the files that were read.\n\n\
         2 of 2 files could not be read: nothing in them was checked.\n\n\
         | File | Reason |\n| --- | --- |\n\
         | src/&#95;&#95;tests&#95;&#95;/add-test.js:1 | Flow is not supported |\n\
         | src/add.js:1 | Flow is not supported |\n\n"
    );
}

#[test]
fn the_markdown_view_lists_three_unread_files_and_counts_the_rest() {
    // A test file is read here, so nothing is said about the grade.
    let root = flow_project("unread-markdown-many", 3);
    write(
        &root,
        "src/ok.test.js",
        "it('is', () => { expect(1).toBe(1); });\n",
    );
    assert_eq!(
        markdown_opening(&root),
        "# Spirolo\n\n\
         5 of 6 files could not be read: nothing in them was checked.\n\n\
         | File | Reason |\n| --- | --- |\n\
         | src/&#95;&#95;tests&#95;&#95;/add-test.js:1 | Flow is not supported |\n\
         | src/add.js:1 | Flow is not supported |\n\
         | src/broken0.js:1 | Unexpected token |\n\n\
         and 2 more files (spirolo list shows them)\n\n"
    );
}

#[test]
fn a_project_read_whole_has_a_bare_grade_and_a_markdown_view_without_a_warning() {
    let root = project("read-whole");
    write(
        &root,
        "src/ok.test.ts",
        "import { it, expect } from 'vitest'\n\
         it('has a value', () => { expect(sum(1, 2)).toBe(3) })\n",
    );
    let lines = human_lines(&root, &[]);
    assert!(
        lines[1].starts_with("Health ") && lines[1].ends_with(')'),
        "{lines:#?}"
    );
    assert_eq!(markdown_opening(&root), "# Spirolo\n\n");
}

#[test]
fn a_file_the_parser_recovers_from_is_read_and_not_counted() {
    // `const c;` is an error the parser reads past: the file's facts are kept, so it is
    // not one of the unread files.
    let root = flow_project("unread-recovered", 0);
    write(&root, "src/half.js", "const c;\n");
    let lines = human_lines(&root, &[]);
    assert!(
        lines[2].starts_with("! 2 of 3 files could not be read"),
        "{lines:#?}"
    );
    assert!(
        !lines.iter().any(|line| line.contains("half.js")),
        "{lines:#?}"
    );
}

#[test]
fn a_baselined_run_names_the_files_it_could_not_read_too() {
    let root = flow_project("unread-baselined", 0);
    spirolo().arg("ratchet").arg(&root).assert().success();
    let lines = human_lines(&root, &[]);
    assert_eq!(
        lines[2], "! 2 of 2 files could not be read: nothing in them was checked",
        "{lines:#?}"
    );
}

#[test]
fn the_agent_view_names_the_files_it_could_not_read() {
    // The agent view printed nothing for this project, as it does for a clean one.
    let root = flow_project("unread-agent", 0);
    let output = spirolo()
        .args(["check", "--agent"])
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "diagnostic\terror\tparse_failed\tsrc/__tests__/add-test.js\tFlow is not supported\n\
         diagnostic\terror\tparse_failed\tsrc/add.js\tFlow is not supported\n"
    );
}

#[test]
fn a_project_read_whole_says_nothing_about_unread_files() {
    let root = project("unread-none");
    write(
        &root,
        "src/ok.test.ts",
        "import { it, expect } from 'vitest'\n\
         it('has a value', () => { expect(sum(1, 2)).toBe(3) })\n",
    );
    let human = human_lines(&root, &[]).join("\n");
    assert!(!human.contains("could not be read"), "{human}");
    let agent = spirolo()
        .args(["check", "--agent"])
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(agent.stdout).unwrap(), "");
}

#[test]
fn a_family_command_and_a_single_rule_run_name_the_unread_files_too() {
    let root = flow_project("unread-family", 0);
    let output = spirolo().arg("audit").arg(&root).output().unwrap();
    let audit = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        audit.lines().nth(2),
        Some("! 2 of 2 files could not be read: nothing in them was checked"),
        "{audit}"
    );
    // `--rule` prints no health line: the warning comes straight under the summary.
    let lines = human_lines(&root, &["--rule", "dead-skip"]);
    assert_eq!(
        lines.get(1).map(String::as_str),
        Some("! 2 of 2 files could not be read: nothing in them was checked"),
        "{lines:#?}"
    );
}

#[test]
fn an_unread_file_is_named_with_the_line_that_stopped_the_parser() {
    let root = project("unread-line");
    write(
        &root,
        "src/late.js",
        "export const a = 1;\nexport const b = 2;\nconst c = ;\n",
    );
    let lines = human_lines(&root, &[]);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("  src/late.js:3 ")),
        "{lines:#?}"
    );
}

#[test]
fn a_file_in_a_language_spirolo_does_not_read_is_named_with_that_reason() {
    // A CoffeeScript file is not read, and the model says why with a warning, not an error.
    let root = project("unread-coffee");
    write(&root, "src/thing.coffee", "square = (x) -> x * x\n");
    let lines = human_lines(&root, &[]);
    let at = lines
        .iter()
        .position(|line| line.starts_with("! 1 of "))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(
        lines[at + 1].starts_with("  src/thing.coffee file inventoried without case extraction"),
        "{lines:#?}"
    );
    let agent = spirolo()
        .args(["check", "--agent"])
        .arg(&root)
        .output()
        .unwrap();
    let agent = String::from_utf8(agent.stdout).unwrap();
    assert!(
        agent.starts_with("diagnostic\twarning\tlanguage_unsupported\tsrc/thing.coffee\t"),
        "{agent}"
    );
}

#[test]
fn the_agent_view_names_every_unread_file_before_its_findings() {
    // Five unread files, past the three the human view lists, and one finding after them.
    let root = flow_project("unread-agent-order", 3);
    write(
        &root,
        "src/skipped.test.js",
        "it.skip('waits', () => {});\n",
    );
    let output = spirolo()
        .args(["check", "--all", "--agent"])
        .arg(&root)
        .output()
        .unwrap();
    let agent = String::from_utf8(output.stdout).unwrap();
    let rows: Vec<&str> = agent.lines().collect();
    assert_eq!(
        rows.iter()
            .filter(|row| row.starts_with("diagnostic\t"))
            .count(),
        5,
        "{agent}"
    );
    assert!(
        rows[..5].iter().all(|row| row.starts_with("diagnostic\t")),
        "{agent}"
    );
    assert!(
        rows.len() > 5 && rows[5].starts_with("dead-skip\t"),
        "{agent}"
    );
}

#[test]
fn a_reason_that_quotes_an_escape_character_does_not_print_it() {
    // The parser's message quotes the character it stopped on. The escape itself must not
    // reach a terminal.
    let root = project("unread-escape");
    write(&root, "src/e.js", "const a = \u{1b}[31m;\n");
    let lines = human_lines(&root, &[]);
    let line = lines
        .iter()
        .find(|line| line.starts_with("  src/e.js:1 "))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(!line.contains('\u{1b}'), "{line:?}");
}

/// `spirolo check` over a small project, with `stdout` as its standard output.
fn check_into(name: &str, stdout: impl Into<std::process::Stdio>) -> std::process::Output {
    std::process::Command::new(assert_cmd::cargo::cargo_bin("spirolo"))
        .arg("check")
        .arg(weak_and_strong(name))
        .stdout(stdout)
        .output()
        .unwrap()
}

#[test]
fn a_reader_that_closed_the_pipe_ends_check_cleanly() {
    // `spirolo check | head`, once `head` has gone: the reading end is closed before the
    // binary starts, so its first write finds a broken pipe whatever the timing.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = check_into("stdout-closed-pipe", writer);
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
}

/// `/dev/full` refuses every write as a full disk does. Linux has it; macOS and Windows have
/// no such target, so the test runs on Linux only.
#[cfg(target_os = "linux")]
#[test]
fn a_stdout_that_cannot_be_written_fails_check_and_says_why() {
    let full = std::fs::File::options()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let output = check_into("stdout-full", full);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("spirolo check: cannot write to stdout: "),
        "{stderr}"
    );
    assert_eq!(output.status.code(), Some(2));
}
