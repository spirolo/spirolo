//! `orphan-test`: a test that exists and never runs.
//!
//! Two kinds, each read straight off the model. *Never collected*: a file a recogniser
//! claimed a test in that no runner gate's include and exclude would collect — the model's
//! [`Uncollected`](spirolo_model::Uncollected) table, filled by scoping with the same
//! file-collection logic the M1 counts match against the runners. Its explain names what
//! left the file out — the workspace boundary (a file outside every member that no config
//! the workspace runs reaches) or the governing config's globs — and says the suite is
//! smaller than it looks. *Source gone*: a test file whose project import does not
//! resolve — an import the model left `missing` — reported at the specifier, so a test left
//! behind by a deleted or moved module is found before the runner errors on it. Both carry
//! severity `warn`. A file no runner collects as far as Spirolo can tell, under a
//! `package.json` it could not read, is undecided: that manifest may name what runs it. A
//! relative import the model left `unknown` is a source-gone the rule could
//! not decide, never a finding: nothing is at its path, but the resolver could not load the
//! tsconfig that applies to it, typically for an `extends` preset only an install provides; or
//! it names a directory and the `package.json` that applies to it is not valid JSON. So is a
//! relative import into the package's build output (`../lib`, `../dist/store`), which a clean
//! checkout lacks and the build makes before the suite runs.

use std::collections::BTreeSet;

use spirolo_model::{Import, Model, TestKind};

use crate::finding::{Evidence, Finding, Location, Outcome, Proposal};
use crate::{Config, Family, Rule, Severity};

/// The `orphan-test` rule. See the module docs for the semantics.
pub struct OrphanTest;

impl Rule for OrphanTest {
    fn name(&self) -> &'static str {
        "orphan-test"
    }

    fn family(&self) -> Family {
        Family::Hygiene
    }

    fn subject(&self) -> crate::Subject {
        crate::Subject::TestFiles
    }

    fn summary(&self) -> &'static str {
        "A test file disagrees with the suite that runs it: no runner gate collects it, or a project import it reads no longer resolves."
    }

    fn default_severity(&self) -> Severity {
        Severity::Warn
    }

    fn run(&self, model: &Model, config: &Config) -> Vec<Finding> {
        let severity = config.severity(self.name(), self.default_severity());
        let mut findings = Vec::new();
        findings.extend(self.never_collected(model, severity, config.propose));
        findings.extend(self.source_gone(model, severity, config.propose));
        crate::finding::sort(&mut findings);
        crate::finding::number_collisions(&mut findings);
        findings
    }
}

impl OrphanTest {
    /// One finding per recognised test file the runner would not collect, at the head of
    /// the file, naming the config and the globs it was judged against; undecided when a
    /// `package.json` that could not be read may say otherwise.
    fn never_collected(&self, model: &Model, severity: Severity, propose: bool) -> Vec<Finding> {
        model
            .uncollected
            .iter()
            .map(|orphan| {
                if let Some(manifest) = &orphan.unread_manifest {
                    return self.unplaced(&orphan.file, manifest, severity, propose);
                }
                let config = orphan.config.as_deref().unwrap_or("the runner defaults");
                Finding {
                    rule: self.name(),
                    severity,
                    outcome: Outcome::Finding,
                    location: Location {
                        file: orphan.file.clone(),
                        line: 1,
                        column: 1,
                    },
                    related: Vec::new(),
                    message: format!(
                        "{} is a test file no runner collects, so it never runs",
                        orphan.file
                    ),
                    evidence: vec![
                        Evidence::new("kind", "never-collected"),
                        Evidence::new(
                            "reason",
                            if orphan.outside_workspace {
                                "outside-workspace"
                            } else {
                                "globs"
                            },
                        ),
                        Evidence::new("config", config),
                        Evidence::new("include", orphan.include.join(", ")),
                        Evidence::new("exclude", orphan.exclude.join(", ")),
                    ],
                    explain: if orphan.outside_workspace {
                        format!(
                            "{} sits outside every member of the workspace, and no runner config \
                             the workspace runs reaches it, so no test run collects it and its \
                             tests never run, whatever its own globs say. The suite is smaller \
                             than it looks. Add its directory to the workspace, move it into a \
                             member, or delete it if it is dead.",
                            orphan.file,
                        )
                    } else {
                        format!(
                            "{} matches none of the include globs {} (or is removed by {}) of \
                             {}, so the runner never collects it and its tests never run. The \
                             suite is smaller than it looks. Add an include glob that covers it, \
                             move it under one that does, or delete it if it is dead.",
                            orphan.file,
                            globs_or_defaults(&orphan.include),
                            globs_or_none(&orphan.exclude),
                            config,
                        )
                    },
                    anchor: "never-collected".to_owned(),
                    test: None,
                    ordinal: 0,
                    proposal: propose.then(|| Proposal::Keep {
                        reason: "add the include glob".to_owned(),
                    }),
                }
            })
            .collect()
    }

    /// A recognised test file under a `package.json` that could not be read, `manifest`:
    /// whether a runner collects it is not known.
    fn unplaced(&self, file: &str, manifest: &str, severity: Severity, propose: bool) -> Finding {
        Finding {
            rule: self.name(),
            severity,
            outcome: Outcome::CouldNotDecide,
            location: Location {
                file: file.to_owned(),
                line: 1,
                column: 1,
            },
            related: Vec::new(),
            message: format!(
                "whether a runner collects {file} is not known: {manifest} could not be read"
            ),
            evidence: vec![
                Evidence::new("kind", "never-collected"),
                Evidence::new("unread", manifest),
            ],
            explain: format!(
                "{file} holds a test, and nothing that was read collects it, but {manifest} could \
                 not be read. That manifest may declare the runner, configure it, or run it from \
                 a script, so whether the test runs is not known. Fix {manifest} and run again."
            ),
            anchor: "never-collected".to_owned(),
            test: None,
            ordinal: 0,
            proposal: propose.then(|| Proposal::Keep {
                reason: format!("fix {manifest} and re-check"),
            }),
        }
    }

    /// One finding per project import a test file leaves unresolved, at the specifier.
    fn source_gone(&self, model: &Model, severity: Severity, propose: bool) -> Vec<Finding> {
        let test_files: BTreeSet<&str> = model
            .test_cases
            .iter()
            .filter(|case| case.kind == TestKind::Test)
            .map(|case| case.file.as_str())
            .collect();
        let mut findings = Vec::new();
        for module in &model.modules {
            if !test_files.contains(module.path.as_str()) {
                continue;
            }
            for import in &module.imports {
                if is_undecided(import) {
                    let cause = unknown_cause(model, &module.path, import);
                    findings.push(self.undecided(&module.path, import, severity, propose, cause));
                    continue;
                }
                if is_build_output(import) {
                    findings.push(self.unbuilt(&module.path, import, severity, propose));
                    continue;
                }
                if !is_missing(import) {
                    continue;
                }
                findings.push(Finding {
                    rule: self.name(),
                    severity,
                    outcome: Outcome::Finding,
                    location: Location::at(module.path.clone(), import.span),
                    related: Vec::new(),
                    message: format!(
                        "the test imports {}, which no longer resolves",
                        import.specifier
                    ),
                    evidence: vec![
                        Evidence::new("kind", "source-gone"),
                        Evidence::new("specifier", import.specifier.clone()),
                    ],
                    explain: format!(
                        "{} imports {}, a project module that does not resolve — deleted or \
                         moved. The runner errors on the file before it runs a single test. \
                         Restore the module, fix the path, or delete the test if the code it \
                         covered is gone.",
                        module.path, import.specifier,
                    ),
                    anchor: import.specifier.clone(),
                    test: None,
                    ordinal: 0,
                    // The specifier names what is missing, not what to delete, and the rule
                    // cannot tell a moved module from a removed one: offer all three repairs.
                    proposal: propose.then(|| Proposal::Keep {
                        reason: "restore the module, fix the path, or delete the test — spirolo \
                                 cannot tell a moved module from a removed one"
                            .to_owned(),
                    }),
                });
            }
        }
        findings
    }

    /// A relative import into the package's build output (`../lib`, `../dist/store`): absent
    /// from a clean checkout, made by the build before the suite runs, so whether the module
    /// is gone is not known.
    fn unbuilt(&self, file: &str, import: &Import, severity: Severity, propose: bool) -> Finding {
        let cause = Cause {
            explain: format!(
                "{file} imports {}, which lands in a directory the package builds into (named \
                 by its package.json entries or a build script's output directory, or a lib/ \
                 or dist/ beside it). A clean checkout has no build output, so whether the \
                 module exists after the build cannot be told. Build the package and run again.",
                import.specifier,
            ),
            repair: "build the package and re-check",
        };
        Finding {
            message: format!(
                "the test imports {}, the package's build output, which is not built here",
                import.specifier
            ),
            ..self.undecided(file, import, severity, propose, cause)
        }
    }

    /// A relative import whose module may or may not be gone, for `cause`.
    fn undecided(
        &self,
        file: &str,
        import: &Import,
        severity: Severity,
        propose: bool,
        cause: Cause,
    ) -> Finding {
        Finding {
            rule: self.name(),
            severity,
            outcome: Outcome::CouldNotDecide,
            location: Location::at(file.to_owned(), import.span),
            related: Vec::new(),
            message: format!(
                "the test imports {}, which could not be resolved to decide",
                import.specifier
            ),
            evidence: vec![
                Evidence::new("kind", "source-gone"),
                Evidence::new("specifier", import.specifier.clone()),
            ],
            explain: cause.explain,
            anchor: import.specifier.clone(),
            test: None,
            ordinal: 0,
            proposal: propose.then(|| Proposal::Keep {
                reason: cause.repair.to_owned(),
            }),
        }
    }
}

/// Why a relative import could not be decided, and what to do about it.
struct Cause {
    explain: String,
    repair: &'static str,
}

/// Why `import`, a relative one written in `file`, was left `unknown`: it names a directory
/// and the `package.json` that applies to it is not valid JSON; or nothing is at its path,
/// under a tsconfig that could not be loaded and whose `rootDirs` may hold the module; or the
/// resolver failed on it before it could tell.
fn unknown_cause(model: &Model, file: &str, import: &Import) -> Cause {
    let specifier = &import.specifier;
    if import.unread_manifest {
        return Cause {
            explain: format!(
                "{file} imports {specifier}, a directory, and the package.json that applies to it \
                 is not valid JSON, so which file the import loads is not known. Fix that \
                 package.json and run again."
            ),
            repair: "fix the package.json that applies and re-check",
        };
    }
    let tsconfig = model
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "tsconfig_unloadable")
        .filter_map(|diagnostic| diagnostic.file.as_deref())
        .filter(|config| {
            // The directory with its final slash, empty at the root.
            let dir = config.rfind('/').map_or("", |slash| &config[..=slash]);
            file.starts_with(dir)
        })
        .max_by_key(|config| config.len());
    if let Some(config) = tsconfig {
        let (detail, fix, repair) = model.tsconfig_faults.get(config).map_or(
            (
                "see the tsconfig_unloadable diagnostic",
                "Install the dependencies the config extends",
                "install the tsconfig's extends and re-check",
            ),
            |fault| {
                (
                    fault.as_str(),
                    "Correct or create the file named",
                    "correct or create the file the tsconfig fails on and re-check",
                )
            },
        );
        return Cause {
            explain: format!(
                "{file} imports {specifier}, and no file is at that path, but the resolver \
                 could not load the tsconfig that applies to it ({detail}), whose rootDirs may \
                 place the module elsewhere. {fix} and run again."
            ),
            repair,
        };
    }
    Cause {
        explain: format!(
            "{file} imports {specifier}, and the resolver failed before it could tell whether a \
             module is there, so whether the source is gone is not known. Check that the path \
             can be read and run again."
        ),
        repair: "check that the path can be read and re-check",
    }
}

/// Whether an import is a relative one into its package's build directory, which only a
/// build fills.
fn is_build_output(import: &Import) -> bool {
    import.reason.as_deref() == Some("build_output")
}

/// Whether an import is a relative one the model left `unknown`, for one of the reasons
/// [`unknown_cause`] tells apart. An unknown bare specifier is no project import for sure.
fn is_undecided(import: &Import) -> bool {
    import.reason.as_deref() == Some("unknown") && import.specifier.starts_with('.')
}

/// Whether an import is a project import the model left unresolved — a dead relative or a
/// dead project alias, both reason `missing`. An external or unknown-package specifier is
/// not a source-gone: it may simply be uninstalled.
fn is_missing(import: &Import) -> bool {
    import.reason.as_deref() == Some("missing")
}

/// The include globs joined for prose, or a phrase for the empty set.
fn globs_or_defaults(globs: &[String]) -> String {
    if globs.is_empty() {
        "(none)".to_owned()
    } else {
        globs.join(", ")
    }
}

/// The exclude globs joined for prose, or `nothing` for the empty set.
fn globs_or_none(globs: &[String]) -> String {
    if globs.is_empty() {
        "nothing".to_owned()
    } else {
        globs.join(", ")
    }
}
