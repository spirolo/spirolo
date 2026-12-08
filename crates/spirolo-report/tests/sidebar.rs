//! The sidebar's `spirolo/rules`, `spirolo/tree` and `spirolo/file` answers, on models and
//! findings built here, under the captured status table with some rules lifted.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[allow(dead_code)]
#[path = "../../spirolo-rules/tests/support/status.rs"]
mod status_fixture;

use std::sync::OnceLock;

use spirolo_model::{
    Coverage, Handler, HandlerLibrary, Language, LineCoverage, Model, Module, MutantStatus,
    Mutants, Pairing, PairingReason, ParseStatus, PatternKind, Run, RunOutcome, Span, TestCase,
    TestKind,
};
use spirolo_report::{sidebar_file, sidebar_rules, sidebar_tree, RulesScope};
use spirolo_rules::{status, Evidence, Family, Finding, Location, Outcome, Severity};

/// The captured table, with three more audit rules proven and `fail-closed-setup` lifted to
/// 19/0, its advisory-tier numbers in the dogfood table, so one family holds five proven
/// rules and another a proven, an advisory and an experimental one.
fn with<R>(run: impl FnOnce() -> R) -> R {
    static TABLE: OnceLock<status::Table> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut table = status_fixture::table().clone();
        for rule in ["handler-drift", "generator-walk", "data-layer-mock"] {
            let row = table.rules.get_mut(rule).unwrap();
            row.verdict = status::Verdict::Pass;
            row.interval = Some([0.9, 1.0]);
        }
        let row = table.rules.get_mut("fail-closed-setup").unwrap();
        row.truths = 19;
        row.falses = 0;
        table
    });
    status::with_table(table, run)
}

fn finding(rule: &str, severity: Severity, outcome: Outcome, file: &str, line: u32) -> Finding {
    Finding {
        rule: spirolo_rules::rule_named(rule).unwrap().name(),
        severity,
        outcome,
        location: Location {
            file: file.to_owned(),
            line,
            column: 1,
        },
        related: Vec::new(),
        message: format!("{rule} at line {line}"),
        evidence: Vec::new(),
        explain: "e".to_owned(),
        anchor: format!("{file}:{line}"),
        test: None,
        ordinal: 0,
        proposal: None,
    }
}

/// One published finding of each editor severity, and a listed one that is not published.
fn findings() -> Vec<Finding> {
    vec![
        // Error, Warning and Information: proven rules keep their severity.
        finding(
            "weak-assertion",
            Severity::Error,
            Outcome::Finding,
            "src/cart.test.ts",
            3,
        ),
        finding(
            "absence-anchor",
            Severity::Warn,
            Outcome::Finding,
            "src/cart.test.ts",
            5,
        ),
        finding(
            "generator-walk",
            Severity::Info,
            Outcome::Finding,
            "src/flow.test.ts",
            2,
        ),
        // Information: an advisory rule's warning.
        finding(
            "fail-closed-setup",
            Severity::Warn,
            Outcome::Finding,
            "src/setup.test.ts",
            1,
        ),
        // Hint: a finding the rule could not decide.
        finding(
            "stale-snapshot",
            Severity::Info,
            Outcome::CouldNotDecide,
            "src/cart.test.ts",
            1,
        ),
        // Listed: never published.
        finding(
            "weak-assertion",
            Severity::Error,
            Outcome::Listed,
            "src/flow.test.ts",
            7,
        ),
    ]
}

#[test]
fn the_rules_summary_orders_each_family_by_tier_then_state_and_counts_each_severity() {
    let rules = with(|| sidebar_rules(&Model::default(), &findings(), RulesScope::Summary));
    let rows: Vec<String> = rules
        .rules
        .iter()
        .map(|rule| {
            let counts = rule.counts;
            assert!(rule.files.is_none(), "files in the summary: {rule:?}");
            format!(
                "{} {} {} {} {}/{}/{}/{} {}",
                rule.rule,
                rule.family,
                rule.tier,
                rule.state,
                counts.error,
                counts.warn,
                counts.info,
                counts.hint,
                rule.file_count
            )
        })
        .collect();
    // Rule, family, tier word, state, error/warn/info/hint counts, files.
    assert_eq!(
        rows,
        [
            "weak-assertion audit proven error 1/0/0/0 1",
            "absence-anchor audit proven warn 0/1/0/0 1",
            "generator-walk audit proven info 0/0/1/0 1",
            "handler-drift audit proven ok 0/0/0/0 0",
            "data-layer-mock audit proven ok 0/0/0/0 0",
            "dead-skip gate proven ok 0/0/0/0 0",
            "fail-closed-setup gate advisory info 0/0/1/0 1",
            "gate-truth gate unproven ok 0/0/0/0 0",
            // Hidden and experimental rules share `unproven`, and sort by state together.
            "stale-snapshot hygiene unproven info 0/0/0/1 1",
            "duplicate-test hygiene unproven ok 0/0/0/0 0",
            "redundant-test hygiene unproven ok 0/0/0/0 0",
            "unused-mock hygiene unproven ok 0/0/0/0 0",
            "orphan-test hygiene unproven ok 0/0/0/0 0",
            "flake-observed flake proven ok 0/0/0/0 0",
            "flake-candidate flake unproven ok 0/0/0/0 0",
            "untested-hotspot impact unproven ok 0/0/0/0 0",
        ]
    );
}

/// One file of a rule: its path, error/warn/info/hint counts, state, and rows (line, message,
/// severity).
type RuleFile = (String, [u32; 4], &'static str, Vec<(u32, String, u8)>);

/// Each rule in `scope` and its files.
fn files(findings: &[Finding], scope: RulesScope) -> Vec<(&'static str, Vec<RuleFile>)> {
    let rules = with(|| sidebar_rules(&Model::default(), findings, scope));
    rules
        .rules
        .into_iter()
        .map(|rule| {
            let files = rule.files.unwrap().into_iter().map(|file| {
                let counts = file.counts;
                (
                    file.path,
                    [counts.error, counts.warn, counts.info, counts.hint],
                    file.state,
                    file.rows
                        .into_iter()
                        .map(|row| (row.line, row.message, row.severity))
                        .collect(),
                )
            });
            (rule.rule, files.collect())
        })
        .collect()
}

#[test]
fn a_family_s_rules_carry_their_files_in_path_order_and_their_rows_in_line_order() {
    let findings = vec![
        finding(
            "weak-assertion",
            Severity::Warn,
            Outcome::Finding,
            "src/cart.test.ts",
            9,
        ),
        finding(
            "weak-assertion",
            Severity::Error,
            Outcome::Finding,
            "src/cart.test.ts",
            3,
        ),
        finding(
            "weak-assertion",
            Severity::Info,
            Outcome::Finding,
            "src/a.test.ts",
            4,
        ),
        finding("absence-anchor", Severity::Warn, Outcome::Finding, "", 0),
        finding(
            "dead-skip",
            Severity::Error,
            Outcome::Finding,
            "src/a.test.ts",
            1,
        ),
    ];
    let row =
        |line: u32, rule: &str, severity: u8| (line, format!("{rule} at line {line}"), severity);
    let audit = files(&findings, RulesScope::Family(Family::Audit));
    assert_eq!(
        audit,
        [
            (
                "weak-assertion",
                vec![
                    (
                        "src/a.test.ts".to_owned(),
                        [0, 0, 1, 0],
                        "info",
                        vec![row(4, "weak-assertion", 3)],
                    ),
                    (
                        "src/cart.test.ts".to_owned(),
                        [1, 1, 0, 0],
                        "error",
                        vec![row(3, "weak-assertion", 1), row(9, "weak-assertion", 2)],
                    ),
                ],
            ),
            (
                "absence-anchor",
                vec![(
                    String::new(),
                    [0, 1, 0, 0],
                    "warn",
                    vec![row(0, "absence-anchor", 2)]
                )],
            ),
            ("handler-drift", vec![]),
            ("generator-walk", vec![]),
            ("data-layer-mock", vec![]),
        ]
    );
}

#[test]
fn untested_hotspot_files_come_by_descending_score_and_other_rules_by_path() {
    let scored = |rule: &str, file: &str, score: &str| Finding {
        evidence: vec![Evidence::new("score", score)],
        ..finding(rule, Severity::Info, Outcome::Finding, file, 1)
    };
    let findings = vec![
        scored("untested-hotspot", "src/a.ts", "2.5"),
        scored("untested-hotspot", "src/b.ts", "9"),
        scored("weak-assertion", "src/a.test.ts", "2.5"),
        scored("weak-assertion", "src/b.test.ts", "9"),
    ];
    let paths = |family| -> Vec<String> {
        files(&findings, RulesScope::Family(family))
            .into_iter()
            .flat_map(|(_, files)| files.into_iter().map(|(path, ..)| path))
            .collect()
    };
    assert_eq!(paths(Family::Impact), ["src/b.ts", "src/a.ts"]);
    assert_eq!(paths(Family::Audit), ["src/a.test.ts", "src/b.test.ts"]);
}

const SPAN: Span = Span {
    start: 0,
    end: 1,
    line: 1,
    column: 1,
};

/// A test case in `file`, recognised by `framework`.
fn case(file: &str, framework: Option<&str>) -> TestCase {
    TestCase {
        file: file.to_owned(),
        span: SPAN,
        framework: framework.map(str::to_owned),
        title: Some("adds an item".to_owned()),
        kind: TestKind::Test,
        suite_path: Vec::new(),
        assertions: Vec::new(),
        throwing_queries: Vec::new(),
        mocks: Vec::new(),
        skip: None,
        each: None,
        loops: Vec::new(),
        modifiers: Vec::new(),
        tags: Vec::new(),
        body_hash: None,
        empty: false,
        context: Vec::new(),
    }
}

fn handler(pattern: &str) -> Handler {
    Handler {
        file: "src/mocks/handlers.ts".to_owned(),
        span: SPAN,
        library: HandlerLibrary::Msw,
        method: Some("get".to_owned()),
        pattern: Some(pattern.to_owned()),
        pattern_kind: PatternKind::String,
    }
}

#[test]
fn the_tree_counts_test_files_per_framework_and_the_handlers_and_their_published_drift() {
    let model = Model {
        root: "/work/shop".into(),
        test_cases: vec![
            case("src/cart.test.ts", Some("vitest")),
            case("src/cart.test.ts", Some("vitest")),
            case("src/flow.test.ts", Some("vitest")),
            case("legacy/old.test.js", Some("jest")),
            case("src/unknown.test.ts", None),
        ],
        handlers: vec![handler("/api/cart"), handler("/api/price")],
        ..Model::default()
    };
    let findings = vec![
        finding(
            "handler-drift",
            Severity::Warn,
            Outcome::Finding,
            "src/cart.test.ts",
            4,
        ),
        finding(
            "handler-drift",
            Severity::Info,
            Outcome::Finding,
            "src/cart.test.ts",
            9,
        ),
        finding(
            "handler-drift",
            Severity::Warn,
            Outcome::Listed,
            "src/flow.test.ts",
            4,
        ),
        finding(
            "weak-assertion",
            Severity::Warn,
            Outcome::Finding,
            "src/flow.test.ts",
            8,
        ),
    ];
    let tree = with(|| sidebar_tree(&model, &findings, Some(4)));
    assert_eq!(tree.root, "/work/shop");
    assert_eq!(
        tree.tests.into_iter().collect::<Vec<_>>(),
        [
            ("jest".to_owned(), 1),
            ("playwright".to_owned(), 0),
            ("vitest".to_owned(), 2),
        ]
    );
    assert_eq!(tree.baseline, Some(4));
    assert_eq!((tree.handlers.count, tree.handlers.drift), (2, 2));
}

#[test]
fn the_tree_has_a_node_per_test_file_and_per_file_with_a_finding_and_dirs_that_sum_them() {
    let model = Model {
        test_cases: vec![
            case("src/cart.test.ts", Some("vitest")),
            case("src/flow.test.ts", Some("vitest")),
            case("src/deep/stock.test.ts", Some("vitest")),
            case("e2e/checkout.spec.ts", Some("playwright")),
        ],
        ..Model::default()
    };
    let findings = vec![
        finding(
            "weak-assertion",
            Severity::Error,
            Outcome::Finding,
            "src/cart.test.ts",
            3,
        ),
        finding(
            "absence-anchor",
            Severity::Warn,
            Outcome::Finding,
            "src/deep/stock.test.ts",
            5,
        ),
        finding(
            "generator-walk",
            Severity::Info,
            Outcome::Finding,
            "src/flow.test.ts",
            2,
        ),
        finding(
            "stale-snapshot",
            Severity::Info,
            Outcome::CouldNotDecide,
            "src/price.ts",
            1,
        ),
        // On no file: the project row.
        finding("dead-skip", Severity::Warn, Outcome::Finding, "", 0),
        // An impact finding and an unpublished one make no node.
        finding(
            "untested-hotspot",
            Severity::Info,
            Outcome::Finding,
            "src/legacy.ts",
            1,
        ),
        finding(
            "weak-assertion",
            Severity::Error,
            Outcome::Listed,
            "src/listed.ts",
            1,
        ),
    ];
    let tree = with(|| sidebar_tree(&model, &findings, None));
    let project = tree.project.unwrap();
    let counts = project.counts;
    assert_eq!(
        (
            [counts.error, counts.warn, counts.info, counts.hint],
            project.state
        ),
        ([0, 1, 0, 0], "warn")
    );
    let nodes: Vec<_> = tree
        .nodes
        .iter()
        .map(|node| {
            let counts = node.counts;
            (
                node.path.as_str(),
                node.kind,
                [counts.error, counts.warn, counts.info, counts.hint],
                node.state,
            )
        })
        .collect();
    assert_eq!(
        nodes,
        [
            ("e2e", "dir", [0, 0, 0, 0], "ok"),
            ("e2e/checkout.spec.ts", "file", [0, 0, 0, 0], "ok"),
            ("src", "dir", [1, 1, 1, 1], "error"),
            ("src/cart.test.ts", "file", [1, 0, 0, 0], "error"),
            ("src/deep", "dir", [0, 1, 0, 0], "warn"),
            ("src/deep/stock.test.ts", "file", [0, 1, 0, 0], "warn"),
            ("src/flow.test.ts", "file", [0, 0, 1, 0], "info"),
            ("src/price.ts", "file", [0, 0, 0, 1], "info"),
        ]
    );
}

fn pairing(test_file: &str, source_module: &str, ambiguous: bool) -> Pairing {
    Pairing {
        test_file: test_file.to_owned(),
        source_module: source_module.to_owned(),
        reason: PairingReason::DirectImport,
        ambiguous,
    }
}

fn coverage(file: &str, hits: &[u64]) -> Coverage {
    Coverage {
        file: file.to_owned(),
        lines: (1..)
            .zip(hits)
            .map(|(line, &hits)| LineCoverage { line, hits })
            .collect(),
    }
}

fn mutant(file: &str, id: &str, status: MutantStatus) -> Mutants {
    Mutants {
        file: file.to_owned(),
        span: SPAN,
        id: id.to_owned(),
        mutator: None,
        status,
        killed_by: Vec::new(),
        covered_by: Vec::new(),
        report: "reports/mutation/mutation.json".to_owned(),
    }
}

fn run(file: &str, run_id: &str) -> Run {
    Run {
        file: file.to_owned(),
        title: "adds an item".to_owned(),
        run_id: run_id.to_owned(),
        attempt: 1,
        title_path: vec!["adds an item".to_owned()],
        outcome: RunOutcome::Passed,
        duration_ms: Some(3),
        retries: None,
        tree_hash: None,
        started_at_ms: None,
        condition: None,
        report: format!("reports/{run_id}.json"),
        runner_home: None,
        joined: None,
    }
}

fn module(path: &str) -> Module {
    Module {
        path: path.to_owned(),
        language: Language::TypeScript,
        parse_status: ParseStatus::Parsed,
        imports: Vec::new(),
        exports: Vec::new(),
        constants: Vec::new(),
        mocks: Vec::new(),
        references: Vec::new(),
        spies: Vec::new(),
        loads: Vec::new(),
        complexity: 1,
        generated: false,
    }
}

/// One panel row: key, state, text, detail and ids.
type PanelRow = (String, &'static str, String, Option<String>, Vec<String>);

/// The kind of `file` and its panel rows.
fn panel(model: &Model, findings: &[Finding], file: &str) -> (&'static str, Vec<PanelRow>) {
    let panel = with(|| sidebar_file(model, findings, file));
    assert_eq!(panel.file, file);
    let rows = panel.rows.into_iter();
    (
        panel.kind,
        rows.map(|row| (row.key, row.state, row.text, row.detail, row.ids))
            .collect(),
    )
}

/// The sorted ids of `findings`.
fn ids<'a>(findings: impl IntoIterator<Item = &'a Finding>) -> Vec<String> {
    let mut ids: Vec<String> = findings.into_iter().map(Finding::id).collect();
    ids.sort();
    ids
}

fn status_line(rule: &str) -> String {
    with(|| status::status_line(rule))
}

/// The test file whose panel [`read_model`] and [`findings_here`] fill.
const FILE: &str = "src/cart.test.ts";

/// [`FILE`] paired with two sources, one of them by a guess, in a project with every input
/// the panel reads, and another test file paired with a third source.
fn read_model() -> Model {
    Model {
        test_cases: vec![
            case(FILE, Some("vitest")),
            case("src/flow.test.ts", Some("vitest")),
        ],
        modules: vec![
            module("src/cart.ts"),
            module("src/money.ts"),
            module("src/flow.ts"),
        ],
        pairings: vec![
            pairing(FILE, "src/money.ts", true),
            pairing(FILE, "src/cart.ts", false),
            pairing("src/flow.test.ts", "src/flow.ts", false),
        ],
        handlers: vec![
            handler("/api/cart"),
            handler("/api/price"),
            handler("/api/stock"),
        ],
        coverage: vec![
            coverage("src/cart.ts", &[2, 0, 1]),
            coverage("src/money.ts", &[0, 3]),
            coverage("src/flow.ts", &[5]),
        ],
        mutants: vec![
            mutant("src/cart.ts", "1", MutantStatus::Killed),
            mutant("src/money.ts", "2", MutantStatus::Survived),
            mutant("src/money.ts", "3", MutantStatus::NoCoverage),
            mutant("src/flow.ts", "4", MutantStatus::Survived),
        ],
        runs: vec![run(FILE, "run-1"), run(FILE, "run-2")],
        ..Model::default()
    }
}

/// Every kind of finding the panel shows on [`FILE`], then two it must leave out.
fn findings_here() -> Vec<Finding> {
    let here = |rule, severity, outcome, line| finding(rule, severity, outcome, FILE, line);
    vec![
        here("handler-drift", Severity::Info, Outcome::Finding, 14),
        here("handler-drift", Severity::Warn, Outcome::Finding, 12),
        here("weak-assertion", Severity::Warn, Outcome::Finding, 9),
        here("weak-assertion", Severity::Error, Outcome::Finding, 3),
        here("dead-skip", Severity::Info, Outcome::Finding, 1),
        here("flake-candidate", Severity::Info, Outcome::Finding, 6),
        here("flake-candidate", Severity::Info, Outcome::Finding, 7),
        here("flake-observed", Severity::Warn, Outcome::Finding, 8),
        here("unused-mock", Severity::Info, Outcome::Finding, 2),
        here("unused-mock", Severity::Info, Outcome::Finding, 4),
        here("orphan-test", Severity::Info, Outcome::CouldNotDecide, 1),
        // Not published, and on another file: in no row.
        here("weak-assertion", Severity::Error, Outcome::Listed, 20),
        finding(
            "weak-assertion",
            Severity::Error,
            Outcome::Finding,
            "src/flow.test.ts",
            3,
        ),
    ]
}

#[test]
fn a_test_file_s_panel_has_its_rows_in_the_fixed_order() {
    let (model, findings) = (read_model(), findings_here());
    let of = |range: std::ops::Range<usize>| ids(&findings[range]);
    assert_eq!(
        panel(&model, &findings, FILE),
        (
            "test",
            vec![
                (
                    "covers".to_owned(),
                    "ok",
                    "src/cart.ts · src/money.ts (ambiguous)".to_owned(),
                    Some("3/5 lines".to_owned()),
                    vec![],
                ),
                (
                    "handlers".to_owned(),
                    "warn",
                    "handler-drift at line 12".to_owned(),
                    Some(status_line("handler-drift")),
                    of(0..2),
                ),
                (
                    "weak-assertion".to_owned(),
                    "error",
                    "2 × line 3: weak-assertion at line 3".to_owned(),
                    Some(status_line("weak-assertion")),
                    of(2..4),
                ),
                (
                    "dead-skip".to_owned(),
                    "info",
                    "1 × line 1: dead-skip at line 1".to_owned(),
                    Some(status_line("dead-skip")),
                    of(4..5),
                ),
                (
                    "flake".to_owned(),
                    "warn",
                    "2 static candidates · 1 observed flips".to_owned(),
                    Some("2 runs ingested".to_owned()),
                    of(5..8),
                ),
                (
                    "mutation".to_owned(),
                    "info",
                    "paired source: 2 of 3 mutants survived".to_owned(),
                    None,
                    vec![],
                ),
                (
                    "hygiene".to_owned(),
                    "info",
                    "unused-mock ×2 · orphan-test ×1".to_owned(),
                    None,
                    of(8..11),
                ),
            ]
        )
    );
}

#[test]
fn a_test_file_s_panel_says_which_input_was_never_read() {
    let unread = Model {
        test_cases: vec![case("src/cart.test.ts", Some("vitest"))],
        ..Model::default()
    };
    assert_eq!(
        panel(&unread, &[], "src/cart.test.ts"),
        (
            "test",
            vec![
                (
                    "covers".to_owned(),
                    "none",
                    "no paired source".to_owned(),
                    Some("no coverage report read".to_owned()),
                    vec![],
                ),
                (
                    "handlers".to_owned(),
                    "none",
                    "no handlers in the project".to_owned(),
                    Some(status_line("handler-drift")),
                    vec![],
                ),
                (
                    "flake".to_owned(),
                    "ok",
                    "no static candidates".to_owned(),
                    Some("no runs ingested".to_owned()),
                    vec![],
                ),
                (
                    "mutation".to_owned(),
                    "none",
                    "no mutation report read".to_owned(),
                    None,
                    vec![],
                ),
                (
                    "hygiene".to_owned(),
                    "ok",
                    "no hygiene findings".to_owned(),
                    None,
                    vec![],
                ),
            ]
        )
    );
}

#[test]
fn a_test_file_s_panel_says_when_an_input_misses_its_paired_source() {
    // Coverage and mutants read for one source only, and handlers with no drift.
    let read = Model {
        test_cases: vec![
            case("src/cart.test.ts", Some("vitest")),
            case("src/flow.test.ts", Some("vitest")),
        ],
        pairings: vec![
            pairing("src/cart.test.ts", "src/cart.ts", false),
            pairing("src/flow.test.ts", "src/flow.ts", false),
        ],
        handlers: vec![handler("/api/cart"), handler("/api/price")],
        coverage: vec![coverage("src/cart.ts", &[1, 0])],
        mutants: vec![mutant("src/cart.ts", "1", MutantStatus::Killed)],
        ..Model::default()
    };
    let rows = |file| {
        let (_, rows) = panel(&read, &[], file);
        rows.into_iter()
            .filter(|(key, ..)| ["covers", "handlers", "mutation"].contains(&key.as_str()))
            .map(|(key, state, text, detail, _)| (key, state, text, detail))
            .collect::<Vec<_>>()
    };
    let handlers = (
        "handlers".to_owned(),
        "ok",
        "2 handlers in the project · no drift in this file".to_owned(),
        Some(status_line("handler-drift")),
    );
    assert_eq!(
        rows("src/cart.test.ts"),
        [
            (
                "covers".to_owned(),
                "ok",
                "src/cart.ts".to_owned(),
                Some("1/2 lines".to_owned()),
            ),
            handlers.clone(),
            (
                "mutation".to_owned(),
                "ok",
                "paired source: 0 of 1 mutants survived".to_owned(),
                None,
            ),
        ]
    );
    assert_eq!(
        rows("src/flow.test.ts"),
        [
            (
                "covers".to_owned(),
                "ok",
                "src/flow.ts".to_owned(),
                Some("no coverage for the paired source".to_owned()),
            ),
            handlers,
            (
                "mutation".to_owned(),
                "none",
                "no mutants for the paired source".to_owned(),
                None,
            ),
        ]
    );
}

#[test]
fn a_source_or_other_file_s_panel_has_a_row_per_rule_that_fired_there() {
    let model = Model {
        test_cases: vec![case("src/cart.test.ts", Some("vitest"))],
        modules: vec![module("src/cart.ts"), module("src/flow.ts")],
        ..Model::default()
    };
    let hotspot = finding(
        "untested-hotspot",
        Severity::Info,
        Outcome::Finding,
        "src/cart.ts",
        1,
    );
    let snapshot = finding(
        "stale-snapshot",
        Severity::Info,
        Outcome::Finding,
        "src/__snapshots__/cart.test.ts.snap",
        4,
    );
    let findings = [hotspot.clone(), snapshot.clone()];
    assert_eq!(
        panel(&model, &findings, "src/cart.ts"),
        (
            "source",
            vec![(
                "untested-hotspot".to_owned(),
                "info",
                "1 × line 1: untested-hotspot at line 1".to_owned(),
                Some(status_line("untested-hotspot")),
                ids([&hotspot]),
            )]
        )
    );
    assert_eq!(
        panel(&model, &findings, "src/__snapshots__/cart.test.ts.snap"),
        (
            "other",
            vec![(
                "stale-snapshot".to_owned(),
                "info",
                "1 × line 4: stale-snapshot at line 4".to_owned(),
                Some(status_line("stale-snapshot")),
                ids([&snapshot]),
            )]
        )
    );
}

#[test]
fn the_rules_params_name_a_family_or_one_rule_and_a_rule_scope_answers_that_rule_alone() {
    assert_eq!(RulesScope::parse(None, None), Ok(RulesScope::Summary));
    assert_eq!(
        RulesScope::parse(Some("gate"), None),
        Ok(RulesScope::Family(Family::Gate))
    );
    assert_eq!(
        RulesScope::parse(Some("weak"), None),
        Err("unknown family: weak".to_owned())
    );
    assert_eq!(
        RulesScope::parse(None, Some("weak")),
        Err("unknown rule: weak".to_owned())
    );
    assert_eq!(
        RulesScope::parse(Some("audit"), Some("weak-assertion")),
        Err("spirolo/rules takes a family or a rule, not both".to_owned())
    );

    let scope = RulesScope::parse(None, Some("dead-skip")).unwrap();
    let findings = [finding(
        "dead-skip",
        Severity::Warn,
        Outcome::Finding,
        "src/cart.test.ts",
        2,
    )];
    assert_eq!(
        files(&findings, scope),
        [(
            "dead-skip",
            vec![(
                "src/cart.test.ts".to_owned(),
                [0, 1, 0, 0],
                "warn",
                vec![(2, "dead-skip at line 2".to_owned(), 2)],
            )],
        )]
    );
}
