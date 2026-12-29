//! Saying so when the project's module resolution could not load, and marking the rows that
//! read it.
//!
//! Under a `tsconfig` it cannot load (one `tsconfig_unloadable` diagnostic per config), the
//! model resolves what does not depend on the part it could not read, and leaves the other
//! imports `unknown`. The usual cause is a checkout before its install: `"extends":
//! "astro/tsconfigs/strict"` names a package `node_modules` does not have yet. A rule that
//! reads imports then sees a graph with holes in it and reports the holes: the dogfood run on
//! a repo before `npm ci` (PR #505) printed 49 orphan-test rows and a dozen untested-hotspot
//! rows that were gone after the install.
//!
//! The run gets one `module_resolution_failed` diagnostic, which JSON carries, and every
//! row of a rule in [`DEPENDENT`] whose file lies under a config that failed, and whose
//! verdict depends on an import left unknown, is marked: an `unreliable` evidence entry and a
//! suffix on its message, so the flag reaches the formats that carry no diagnostics (SARIF,
//! Markdown, annotations, the agent view). A root config that fails can mark rows in the whole
//! project; one stale package's config (an `archive/` app extending a removed preset) marks
//! only the rows under it.
//!
//! How loudly the human report says so follows how much of the project is affected. The
//! diagnostic is a `warning`, printed under the health line, when the root config failed or
//! the dependencies are not installed: the project's own graph has holes. When only nested
//! configs failed in an installed project, it is `info`, one closing ` note` line: the
//! project loaded, and a few stale packages did not.
//!
//! Rows are marked, not dropped: the exit code, the finding ids and a baseline's counts stay
//! what they would be, so a CI job without an install neither passes silently nor sees
//! rows vanish and come back.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use spirolo_model::{Diagnostic, Import, Model, Severity};
use spirolo_rules::{Evidence, Finding, Outcome};

/// The rules a hole in the import graph turns into rows that should not be there, and the
/// imports a row of each depends on:
/// - `orphan-test`: a source-gone row is a relative import that did not resolve; one left
///   unknown is a `could not decide` that names it. A never-collected row names no import: the
///   file would run after all if a collected test imported it, and any hole in what those
///   import may lead to it;
/// - `untested-hotspot`: weakness is whether a test reaches the module through imports, so
///   an unreached module scores 1.0, and any hole in what the tests import may lead to it;
/// - `unused-mock`: a mock whose test's import closure has an unresolved import is a
///   `could not decide` that lists the unresolved specifiers;
/// - `absence-anchor`: a throwing helper exempts a test only when it lives in the test file
///   or in a module that file's own imports resolve to.
///
/// The other rules that read imports only miss rows on a hole, or fall back to the
/// specifier joined to the file's directory: `flake-candidate` and `duplicate-test` resolve
/// a relative import that way (a bare worktree gives `flake-candidate` the findings an
/// installed one does), and `data-layer-mock` also matches a mock by its specifier.
const DEPENDENT: [(&str, Reads); 4] = [
    ("orphan-test", Reads::NamedOrCollected),
    ("untested-hotspot", Reads::TestImports),
    ("unused-mock", Reads::Unresolved),
    ("absence-anchor", Reads::OwnImports),
];

/// The imports a row's verdict depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reads {
    /// The imports of every test file, and of what they import in turn.
    TestImports,
    /// The imports of the row's own file.
    OwnImports,
    /// The import of the row's own file that its `specifier` evidence names; without one, the
    /// imports of every file a runner collects, and of what they import in turn.
    NamedOrCollected,
    /// The specifiers a row that could not be decided lists as `unresolved` evidence.
    Unresolved,
}

/// The diagnostic code of a run whose module resolution could not load.
pub(crate) const CODE: &str = "module_resolution_failed";

/// How many failed directories, or files at fault, the diagnostic names before it counts the
/// rest.
const NAMED: usize = 3;

/// A run whose module resolution could not load: which configs failed, under which
/// directories, and how much it left unresolved.
pub(crate) struct Failure {
    /// The repo-relative directories of the configs that failed, sorted; `""` is the root.
    scopes: Vec<String>,
    /// How many configs failed.
    configs: usize,
    /// The file and the specifier of each import under the failed directories that was left
    /// unknown.
    unknown: Vec<(String, String)>,
    /// Every specifier left unknown there, in an import, a module mock or a registry load.
    specifiers: BTreeSet<String>,
    /// Whether a test file has one of those imports, itself or in what it imports in turn.
    tests_reach_unknown: bool,
    /// The same for the files a runner collects, those with no recognised test included.
    collected_reach_unknown: bool,
    /// What is wrong with the configs that fail on a file at fault itself, each once.
    faults: Vec<String>,
    /// How many configs failed for want of a package they extend.
    missing_package: usize,
    /// Whether the root's dependencies are declared and not installed.
    uninstalled: bool,
}

impl Failure {
    /// The failure of `model`, built from `root`, or `None` when every tsconfig loaded.
    pub(crate) fn of(model: &Model, root: &Path) -> Option<Self> {
        let mut scopes: Vec<String> = model
            .diagnostics
            .iter()
            .filter(|d| d.code == "tsconfig_unloadable")
            .filter_map(|d| d.file.as_deref())
            .map(|file| file.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned())
            .collect();
        if scopes.is_empty() {
            return None;
        }
        let configs = scopes.len();
        scopes.sort();
        scopes.dedup();
        let mut faults: Vec<String> = model.tsconfig_faults.values().cloned().collect();
        faults.sort();
        faults.dedup();
        let mut failure = Self {
            scopes,
            configs,
            unknown: Vec::new(),
            specifiers: BTreeSet::new(),
            tests_reach_unknown: false,
            collected_reach_unknown: false,
            faults,
            missing_package: configs.saturating_sub(model.tsconfig_faults.len()),
            uninstalled: uninstalled(root),
        };
        let is_unknown = |reason: &Option<String>| reason.as_deref() == Some("unknown");
        for module in &model.modules {
            if !failure.covers(&module.path) {
                continue;
            }
            for import in module.imports.iter().filter(|i| is_unknown(&i.reason)) {
                failure
                    .unknown
                    .push((module.path.clone(), import.specifier.clone()));
                failure.specifiers.insert(import.specifier.clone());
            }
            let mocks = module.mocks.iter().filter(|mock| is_unknown(&mock.reason));
            let loads = module.loads.iter().filter(|load| is_unknown(&load.reason));
            failure.specifiers.extend(
                mocks
                    .filter_map(|mock| mock.target.clone())
                    .chain(loads.map(|load| load.specifier.clone())),
            );
        }
        let importers: Vec<&str> = failure.unknown.iter().map(|(file, _)| &**file).collect();
        failure.tests_reach_unknown = !model.test_distances(&importers).is_empty();
        failure.collected_reach_unknown = collected_reach(model, &importers);
        Some(failure)
    }

    /// Whether the project's own graph has holes — the root config failed, or nothing is
    /// installed — so the human report says so under the health line, not in a closing note.
    fn loud(&self) -> bool {
        self.uninstalled || self.scopes.iter().any(String::is_empty)
    }

    /// Why the configs could not be loaded, and what to do about it: the files at fault, then
    /// the install, which is advised only when a config misses a package.
    fn advice(&self) -> (String, String) {
        let mut causes = Vec::new();
        let mut fixes = Vec::new();
        if !self.faults.is_empty() {
            causes.push(first(&self.faults, "file at fault", "files at fault"));
            fixes.push(format!(
                "correct or create the {} named",
                plural(self.faults.len(), "file", "files")
            ));
        }
        if self.missing_package > 0 {
            let (cause, fix) = if self.uninstalled {
                (
                    "dependencies are not installed (package.json declares them, there is no \
                     node_modules)",
                    "install dependencies, e.g. `npm ci`",
                )
            } else {
                (
                    "a tsconfig extends a package that is not installed",
                    "install the package the tsconfig extends or correct the path",
                )
            };
            causes.push(cause.to_owned());
            fixes.push(fix.to_owned());
        }
        (
            causes.join(", and "),
            format!("{}, then rerun", fixes.join(", and ")),
        )
    }

    /// The `module_resolution_failed` diagnostic, once `marked` rows are marked. Loud, a
    /// `warning` whose `; `-separated clauses (what was left unresolved, the cause, the fix,
    /// what is marked) the human report prints one a line; else an `info` the report prints
    /// as one closing ` note`.
    pub(crate) fn diagnostic(&self, marked: usize) -> Diagnostic {
        let imports = format!(
            "{} {}",
            self.unknown.len(),
            plural(self.unknown.len(), "import was", "imports were")
        );
        let configs = format!(
            "{} {}",
            self.configs,
            plural(self.configs, "tsconfig", "tsconfigs")
        );
        let rows = format!("{marked} {}", plural(marked, "row", "rows"));
        let (severity, message) = if self.loud() {
            let (cause, fix) = self.advice();
            (
                Severity::Warning,
                format!(
                    "{imports} left unresolved under {configs} that could not be loaded; likely \
                     cause: {cause}; fix: {fix}; marked unreliable until then: {rows} of {}{}",
                    DEPENDENT.map(|(rule, _)| rule).join(", "),
                    if self.scopes.iter().any(String::is_empty) {
                        String::new()
                    } else {
                        format!(" under {}", named(&self.scopes))
                    },
                ),
            )
        } else {
            (
                Severity::Info,
                format!(
                    "module resolution failed for {configs} in nested directories ({}): \
                     {imports} left unresolved, {rows} under them marked unreliable; spirolo list \
                     shows the configs",
                    named(&self.scopes),
                ),
            )
        };
        Diagnostic {
            code: CODE.to_owned(),
            severity,
            file: None,
            span: None,
            message,
        }
    }

    /// Mark every row whose verdict an unknown import weakens as unreliable: an
    /// `unreliable` evidence entry, kept in key order, and a suffix on the message. Returns
    /// how many rows it marked.
    pub(crate) fn mark(&self, findings: &mut [Finding]) -> usize {
        let mut marked = 0;
        for finding in findings.iter_mut().filter(|finding| self.weakens(finding)) {
            finding
                .evidence
                .push(Evidence::new("unreliable", "module resolution failed"));
            finding.evidence.sort_by(|a, b| a.key.cmp(&b.key));
            finding
                .message
                .push_str(" (unreliable: module resolution failed)");
            marked += 1;
        }
        marked
    }

    /// Whether the verdict of `finding` depends on an import that was left unknown.
    fn weakens(&self, finding: &Finding) -> bool {
        let file = &finding.location.file;
        let Some((_, reads)) = DEPENDENT.iter().find(|(rule, _)| *rule == finding.rule) else {
            return false;
        };
        self.covers(file)
            && match reads {
                Reads::TestImports => self.tests_reach_unknown,
                Reads::OwnImports => self.unknown.iter().any(|(importer, _)| importer == file),
                Reads::NamedOrCollected => {
                    evidence(finding, "specifier").map_or(self.collected_reach_unknown, |named| {
                        self.unknown
                            .iter()
                            .any(|(importer, specifier)| importer == file && specifier == named)
                    })
                }
                Reads::Unresolved => {
                    finding.outcome == Outcome::CouldNotDecide
                        && evidence(finding, "unresolved").is_some_and(|listed| {
                            listed
                                .split(", ")
                                .any(|named| self.specifiers.contains(named))
                        })
                }
            }
    }

    /// Whether `file` lies under a config that failed.
    fn covers(&self, file: &str) -> bool {
        self.scopes.iter().any(|scope| {
            scope.is_empty()
                || file
                    .strip_prefix(scope.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }
}

/// The value of the evidence `finding` gives under `key`.
fn evidence<'f>(finding: &'f Finding, key: &str) -> Option<&'f str> {
    finding
        .evidence
        .iter()
        .find(|entry| entry.key == key)
        .map(|entry| entry.value.as_str())
}

/// Whether a file a runner collects is one of `modules`, or imports one directly or through
/// others.
fn collected_reach(model: &Model, modules: &[&str]) -> bool {
    let imports: HashMap<&str, &[Import]> = model
        .modules
        .iter()
        .map(|module| (module.path.as_str(), module.imports.as_slice()))
        .collect();
    let modules: HashSet<&str> = modules.iter().copied().collect();
    let mut stack: Vec<&str> = model.test_files.iter().map(|test| &*test.file).collect();
    let mut seen: HashSet<&str> = stack.iter().copied().collect();
    while let Some(file) = stack.pop() {
        if modules.contains(file) {
            return true;
        }
        for import in imports.get(file).copied().unwrap_or_default() {
            if let Some(target) = import.resolved.as_deref() {
                if seen.insert(target) {
                    stack.push(target);
                }
            }
        }
    }
    false
}

/// The failed directories `scopes` for the message: the first few, then a count of the
/// rest.
fn named(scopes: &[String]) -> String {
    let dirs: Vec<String> = scopes.iter().map(|scope| format!("{scope}/")).collect();
    first(&dirs, "directory", "directories")
}

/// The first few of `items`, then a count of the rest, each of which is `one`.
fn first(items: &[String], one: &'static str, many: &'static str) -> String {
    let shown = items[..items.len().min(NAMED)].join(", ");
    match items.len().saturating_sub(NAMED) {
        0 => shown,
        more => format!("{shown} and {more} more {}", plural(more, one, many)),
    }
}

/// Whether the root's `package.json` declares dependencies and no `node_modules` sits
/// beside it.
fn uninstalled(root: &Path) -> bool {
    if root.join("node_modules").is_dir() {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(root.join("package.json")) else {
        return false;
    };
    let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    ["dependencies", "devDependencies"].iter().any(|key| {
        manifest[key]
            .as_object()
            .is_some_and(|deps| !deps.is_empty())
    })
}

/// `one` for a count of one, `many` otherwise.
const fn plural(count: usize, one: &'static str, many: &'static str) -> &'static str {
    if count == 1 {
        one
    } else {
        many
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use spirolo_rules::status::Verdict;
    use spirolo_rules::{Evidence, Finding, Location, Outcome, Severity};

    use super::{named, Failure};

    /// A failure of the configs in `scopes` that leaves a hole in what the tests import.
    fn failure(scopes: &[&str]) -> Failure {
        Failure {
            scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
            configs: scopes.len(),
            unknown: Vec::new(),
            specifiers: BTreeSet::new(),
            tests_reach_unknown: true,
            collected_reach_unknown: true,
            faults: Vec::new(),
            missing_package: 1,
            uninstalled: false,
        }
    }

    fn row(rule: &'static str, file: &str) -> Finding {
        Finding {
            rule,
            severity: Severity::Warn,
            outcome: Outcome::Finding,
            location: Location {
                file: file.to_owned(),
                line: 1,
                column: 1,
            },
            related: Vec::new(),
            message: "scores 10.00".to_owned(),
            evidence: vec![
                Evidence::new("churn", "1"),
                Evidence::new("weakness", "1.00"),
            ],
            explain: String::new(),
            anchor: file.to_owned(),
            test: None,
            ordinal: 0,
            proposal: None,
        }
    }

    #[test]
    fn a_dependent_row_is_marked_and_keeps_its_identity_severity_and_outcome() {
        let mut findings = vec![row("untested-hotspot", "src/lib/glossary.ts")];
        let before = findings[0].clone();
        failure(&[""]).mark(&mut findings);
        let after = &findings[0];
        assert_eq!(after.id(), before.id());
        assert_eq!(after.severity, before.severity);
        assert_eq!(after.outcome, before.outcome);
        assert_eq!(
            after.message,
            "scores 10.00 (unreliable: module resolution failed)"
        );
        let keys: Vec<&str> = after.evidence.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["churn", "unreliable", "weakness"]);
    }

    #[test]
    fn a_row_of_a_rule_that_reads_no_import_is_left_alone() {
        let mut findings = vec![row("fail-closed-setup", "vitest.config.ts")];
        let before = findings.clone();
        failure(&[""]).mark(&mut findings);
        assert_eq!(findings, before);
    }

    #[test]
    fn a_nested_config_marks_only_the_rows_under_it() {
        let mut findings = vec![
            row("untested-hotspot", "archive/app/src/a.ts"),
            row("untested-hotspot", "archive/app-two/src/b.ts"),
            row("untested-hotspot", "packages/ui/src/c.ts"),
        ];
        failure(&["archive/app"]).mark(&mut findings);
        let marked: Vec<bool> = findings
            .iter()
            .map(|f| f.evidence.iter().any(|e| e.key == "unreliable"))
            .collect();
        assert_eq!(marked, [true, false, false]);
    }

    #[test]
    fn the_message_names_the_first_failed_directories_and_counts_the_rest() {
        let scopes =
            |scopes: &[&str]| -> Vec<String> { scopes.iter().map(|s| (*s).to_owned()).collect() };
        assert_eq!(named(&scopes(&["packages/ui"])), "packages/ui/");
        assert_eq!(
            named(&scopes(&["a", "b", "c", "d", "e"])),
            "a/, b/, c/ and 2 more directories"
        );
    }

    #[test]
    fn the_project_failing_is_a_warning_and_nested_configs_alone_an_info() {
        use spirolo_model::Severity::{Info, Warning};
        let severity = |scopes: &[&str], uninstalled: bool| {
            Failure {
                uninstalled,
                ..failure(scopes)
            }
            .diagnostic(1)
            .severity
        };
        assert_eq!(severity(&["", "packages/ui"], false), Warning);
        assert_eq!(severity(&["prototypes/dental"], true), Warning);
        assert_eq!(severity(&["prototypes/dental"], false), Info);
    }

    /// `check --all` over a copy of the Astro site fixture without its install, with
    /// untested-hotspot opted into `warn` and every other rule at `info`, under a table where
    /// untested-hotspot's verdict is `verdict`: the run's exit code and the hotspot row.
    fn gated_run(name: &str, verdict: Verdict) -> (u8, serde_json::Value) {
        use clap::Parser as _;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("resolution-{name}"));
        let _ = std::fs::remove_dir_all(&root);
        copy(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/resolution-astro-site/project"),
            &root,
        );
        // An alias only the uninstalled base could map: the hole the hotspot row depends on.
        let test = root.join("tests/content/glossary-index.test.ts");
        let source = std::fs::read_to_string(&test).unwrap();
        std::fs::write(&test, source.replace("../../src/", "@/")).unwrap();
        let mut rules: serde_json::Map<String, serde_json::Value> = spirolo_rules::registry()
            .iter()
            .map(|rule| (rule.name().into(), "info".into()))
            .collect();
        rules.insert(
            "untested-hotspot".into(),
            serde_json::json!({ "severity": "warn" }),
        );
        std::fs::write(
            root.join(".spirolorc.jsonc"),
            serde_json::json!({ "rules": rules }).to_string(),
        )
        .unwrap();
        let mut table = spirolo_rules::status::parse(include_str!(
            "../../spirolo-rules/tests/fixtures/rule-status-939f0af.json"
        ))
        .unwrap();
        table.rules.get_mut("untested-hotspot").unwrap().verdict = verdict;
        spirolo_rules::status::with_table(Box::leak(Box::new(table)), || {
            let args = [
                "spirolo",
                "check",
                root.to_str().unwrap(),
                "--all",
                "--format",
                "json",
            ];
            let crate::Command::Check(check) = crate::Cli::try_parse_from(args).unwrap().command
            else {
                unreachable!()
            };
            let (json, code) = crate::render_check(&check.common, None, false).unwrap();
            let json: serde_json::Value = serde_json::from_str(&json).unwrap();
            let row = json["findings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|finding| finding["rule"] == "untested-hotspot")
                .unwrap()
                .clone();
            (code, row)
        })
    }

    #[test]
    fn a_marked_row_a_project_opted_into_gating_still_gates() {
        // An advisory verdict lets the override through: the marked row stays `warn` and the
        // run exits 1, so a CI job without an install fails rather than passes.
        let (code, row) = gated_run("gates", Verdict::Unadjudicated);
        assert!(row["message"]
            .as_str()
            .unwrap()
            .ends_with("(unreliable: module resolution failed)"));
        assert_eq!(row["severity"], "warn");
        assert_eq!(code, 1);
    }

    #[test]
    fn a_marked_row_of_a_hidden_rule_never_gates() {
        // A FAIL or DROPPED verdict hides the rule and refuses the override: marking changes
        // nothing about that, the row is `info` and the run exits 0.
        for (name, verdict) in [("fail", Verdict::Fail), ("dropped", Verdict::Dropped)] {
            let (code, row) = gated_run(name, verdict);
            assert!(row["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["key"] == "unreliable"));
            assert_eq!(row["severity"], "info", "{name}");
            assert_eq!(code, 0, "{name}");
        }
    }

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
}
