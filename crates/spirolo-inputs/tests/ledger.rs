//! The run ledger's formats on both sides: the run file `spirolo flake ingest` writes and
//! reads back, the `run.json` sidecar beside a run's reports, and the default run id.
//!
//! Every run file and sidecar here is written by hand, on invented files.

mod damage;

use proptest::prelude::*;
use spirolo_inputs::{
    content_run_id, read_run_file, read_sidecar, RunContext, RunFile, Sidecar, SidecarHome,
};
use spirolo_model::{JoinedCase, Run, RunOutcome, Severity, Span, TestCase, TestKind};

/// 2026-10-01T10:00:00Z in milliseconds since the Unix epoch.
const STARTED: u64 = 1_790_848_800_000;

/// What the binary knows about the run it ingests from `reports/vitest.json`.
fn context() -> RunContext {
    RunContext {
        runner_home: Some("vitest@shop".to_owned()),
        report: "reports/vitest.json".to_owned(),
        root: "/work/shop".to_owned(),
        run_id: "run-1".to_owned(),
        attempt: 0,
        condition: Some("idle".to_owned()),
        tree_hash: Some("abc123".to_owned()),
    }
}

/// The row a report reader gives under [`context`] for a test of `file` at `title_path`.
fn run(
    file: &str,
    title_path: &[&str],
    outcome: RunOutcome,
    duration_ms: Option<u64>,
    retries: Option<u32>,
) -> Run {
    Run {
        file: file.to_owned(),
        title: title_path.join(" > "),
        run_id: "run-1".to_owned(),
        attempt: 0,
        title_path: title_path.iter().map(|part| (*part).to_owned()).collect(),
        outcome,
        duration_ms,
        retries,
        tree_hash: Some("abc123".to_owned()),
        started_at_ms: Some(STARTED),
        condition: Some("idle".to_owned()),
        report: "reports/vitest.json".to_owned(),
        runner_home: Some("vitest@shop".to_owned()),
        joined: None,
    }
}

/// A `TestCase` of kind test at `file`, `suite_path` and `title`, its span at `start`.
fn test_case(file: &str, suite_path: &[&str], title: &str, start: u32) -> TestCase {
    TestCase {
        file: file.to_owned(),
        span: Span::new(start, start + 1),
        framework: Some("vitest".to_owned()),
        title: Some(title.to_owned()),
        kind: TestKind::Test,
        suite_path: suite_path.iter().map(|part| (*part).to_owned()).collect(),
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

/// Two files' rows, not in the order a run file sorts them.
fn report_rows() -> Vec<Run> {
    vec![
        run(
            "src/price.test.ts",
            &["price", "rounds half up"],
            RunOutcome::Failed,
            Some(12),
            None,
        ),
        run(
            "src/cart.test.ts",
            &["cart", "adds an item"],
            RunOutcome::PassedOnRetry,
            Some(30),
            Some(1),
        ),
        run(
            "src/price.test.ts",
            &["price", "adds tax"],
            RunOutcome::Passed,
            None,
            None,
        ),
    ]
}

/// The run file of [`report_rows`] under [`context`], as written to disk.
const RUN_FILE: &str = r#"{
  "version": 1,
  "run_id": "run-1",
  "tree_hash": "abc123",
  "condition": "idle",
  "started_at_ms": 1790848800000,
  "report": "reports/vitest.json",
  "runner_home": "vitest@shop",
  "tests": [
    {
      "file": "src/cart.test.ts",
      "title_path": [
        "cart",
        "adds an item"
      ],
      "attempt": 0,
      "outcome": "passed_on_retry",
      "duration_ms": 30,
      "retries": 1
    },
    {
      "file": "src/price.test.ts",
      "title_path": [
        "price",
        "adds tax"
      ],
      "attempt": 0,
      "outcome": "passed",
      "duration_ms": null,
      "retries": null
    },
    {
      "file": "src/price.test.ts",
      "title_path": [
        "price",
        "rounds half up"
      ],
      "attempt": 0,
      "outcome": "failed",
      "duration_ms": 12,
      "retries": null
    }
  ]
}
"#;

#[test]
fn a_run_file_is_pretty_json_at_version_1_with_its_tests_sorted_and_a_trailing_newline() {
    let file = RunFile::new(&context(), &report_rows());

    assert_eq!(file.to_json(), RUN_FILE);
}

#[test]
fn a_run_file_reads_back_into_its_rows_each_joined_to_its_test_case_or_kept_unjoined() {
    let bytes = RunFile::new(&context(), &report_rows()).to_json();
    // `adds tax` is still in the tree; `rounds half up` was renamed since the run.
    let test_cases = [
        test_case("src/price.test.ts", &["price"], "adds tax", 40),
        test_case("src/price.test.ts", &["price"], "rounds to cents", 90),
    ];

    let tables = read_run_file(".spirolo/runs/run-1.json", bytes.as_bytes(), &test_cases);

    let mut adds_tax = report_rows().remove(2);
    adds_tax.joined = Some(JoinedCase {
        file: "src/price.test.ts".to_owned(),
        span: Span::new(40, 41),
    });
    let expected = vec![report_rows().remove(1), adds_tax, report_rows().remove(0)];
    assert_eq!(tables.runs, expected);
    assert_eq!(tables.diagnostics, vec![]);
}

#[test]
fn a_run_file_whose_tests_are_out_of_order_reads_back_into_sorted_rows() {
    // Its price test before its cart test, as a hand edit or a merge can leave a run file.
    let bytes = br#"{
  "version": 1,
  "run_id": "run-1",
  "tree_hash": "abc123",
  "condition": "idle",
  "started_at_ms": 1790848800000,
  "report": "reports/vitest.json",
  "runner_home": "vitest@shop",
  "tests": [
    { "file": "src/price.test.ts", "title_path": ["price", "adds tax"], "attempt": 0,
      "outcome": "passed", "duration_ms": null, "retries": null },
    { "file": "src/cart.test.ts", "title_path": ["cart", "adds an item"], "attempt": 0,
      "outcome": "passed_on_retry", "duration_ms": 30, "retries": 1 }
  ]
}
"#;

    let tables = read_run_file(".spirolo/runs/run-1.json", bytes, &[]);

    let expected = vec![report_rows().remove(1), report_rows().remove(2)];
    assert_eq!(tables.runs, expected);
    assert_eq!(tables.diagnostics, vec![]);
}

#[test]
fn two_attempts_of_one_test_are_written_in_attempt_order_and_read_back_with_their_numbers() {
    let attempt = |attempt, outcome| Run {
        attempt,
        ..run(
            "src/cart.test.ts",
            &["cart", "adds an item"],
            outcome,
            None,
            None,
        )
    };
    let rows = [
        attempt(1, RunOutcome::Passed),
        attempt(0, RunOutcome::Failed),
    ];

    let file = RunFile::new(&context(), &rows);
    let tables = read_run_file(".spirolo/runs/run-1.json", file.to_json().as_bytes(), &[]);

    let written: Vec<u32> = file.tests.iter().map(|test| test.attempt).collect();
    assert_eq!(written, vec![0, 1]);
    assert_eq!(tables.runs, vec![rows[1].clone(), rows[0].clone()]);
}

#[test]
fn a_run_without_a_runner_home_is_written_without_that_key_and_reads_back_without_one() {
    let context = RunContext {
        runner_home: None,
        ..context()
    };
    let row = Run {
        runner_home: None,
        ..run(
            "src/cart.test.ts",
            &["cart", "adds an item"],
            RunOutcome::Passed,
            Some(30),
            None,
        )
    };
    // The layout run files had before runner homes, which older ledgers still hold.
    let expected = r#"{
  "version": 1,
  "run_id": "run-1",
  "tree_hash": "abc123",
  "condition": "idle",
  "started_at_ms": 1790848800000,
  "report": "reports/vitest.json",
  "tests": [
    {
      "file": "src/cart.test.ts",
      "title_path": [
        "cart",
        "adds an item"
      ],
      "attempt": 0,
      "outcome": "passed",
      "duration_ms": 30,
      "retries": null
    }
  ]
}
"#;

    let bytes = RunFile::new(&context, std::slice::from_ref(&row)).to_json();
    let tables = read_run_file(".spirolo/runs/run-1.json", expected.as_bytes(), &[]);

    assert_eq!(bytes, expected);
    assert_eq!(tables.runs, vec![row]);
    assert_eq!(tables.diagnostics, vec![]);
}

#[test]
fn bytes_that_are_not_a_run_file_give_one_unreadable_diagnostic_and_no_rows() {
    // A vitest report committed where a run file belongs, a run file cut off mid-write,
    // a run file whose test has an outcome the format does not have, and one without its
    // tree hash.
    let cut = &RUN_FILE[..RUN_FILE.len() / 2];
    let unknown_outcome = RUN_FILE.replace("\"passed_on_retry\"", "\"flaky\"");
    let no_tree_hash = RUN_FILE.replace("  \"tree_hash\": \"abc123\",\n", "");
    for bytes in [
        r#"{"numTotalTests": 1, "testResults": []}"#,
        cut,
        &unknown_outcome,
        &no_tree_hash,
    ] {
        let tables = read_run_file(".spirolo/runs/run-1.json", bytes.as_bytes(), &[]);

        assert_eq!(tables.runs, vec![], "{bytes}");
        assert_eq!(tables.diagnostics.len(), 1, "{bytes}");
        let diagnostic = &tables.diagnostics[0];
        assert_eq!(diagnostic.code, "run_file_unreadable");
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.file.as_deref(), Some(".spirolo/runs/run-1.json"));
        assert_eq!(diagnostic.span, None);
        let opening = ".spirolo/runs/run-1.json is not a readable run file: ";
        assert!(
            diagnostic.message.starts_with(opening),
            "{}",
            diagnostic.message
        );
    }
}

#[test]
fn a_sidecar_gives_its_fields_and_ignores_keys_it_does_not_know() {
    let bytes = br#"{
  "tree_hash": "abc123",
  "condition": "load",
  "runner_home": "vitest@shop",
  "started": "2026-10-01T10:00:00Z",
  "homes": [
    { "home": "packages/shop", "runner": "vitest", "pid": 4242 },
    { "home": "packages/api", "runner": "jest", "exit_code": 1 }
  ]
}"#;

    let sidecar = read_sidecar(bytes);

    assert_eq!(
        sidecar,
        Ok(Sidecar {
            tree_hash: Some("abc123".to_owned()),
            condition: Some("load".to_owned()),
            runner_home: Some("vitest@shop".to_owned()),
            homes: vec![
                SidecarHome {
                    home: "packages/shop".to_owned(),
                    runner: "vitest".to_owned(),
                },
                SidecarHome {
                    home: "packages/api".to_owned(),
                    runner: "jest".to_owned(),
                },
            ],
        })
    );
}

#[test]
fn a_sidecar_that_gives_only_a_tree_hash_reads_with_every_other_field_absent() {
    let sidecar = read_sidecar(br#"{"tree_hash": "abc123"}"#);

    assert_eq!(
        sidecar,
        Ok(Sidecar {
            tree_hash: Some("abc123".to_owned()),
            ..Sidecar::default()
        })
    );
}

#[test]
fn a_sidecar_that_is_not_an_object_of_that_shape_is_an_error() {
    // Not JSON, a string, a tree hash that is a number, and a home without its runner.
    let bad: [&[u8]; 4] = [
        b"tree_hash=abc123",
        br#""abc123""#,
        br#"{"tree_hash": 7}"#,
        br#"{"homes": [{"home": "packages/shop"}]}"#,
    ];
    for bytes in bad {
        let sidecar = read_sidecar(bytes);

        assert!(
            sidecar.as_ref().is_err_and(|message| !message.is_empty()),
            "{}: {sidecar:?}",
            String::from_utf8_lossy(bytes)
        );
    }
}

#[test]
fn the_default_run_id_is_the_reports_128_bit_xxh3_in_lowercase_hex() {
    let report = b"{\"numTotalTests\": 1}\n";

    // The id the reference xxHash library (0.8.4) gives for these bytes; changing the hash
    // renames every run.
    assert_eq!(content_run_id(report), "28dd974f138b41adbdd67520ac299468");
    assert_eq!(
        content_run_id(report),
        content_run_id(b"{\"numTotalTests\": 1}\n")
    );
    assert_ne!(
        content_run_id(report),
        content_run_id(b"{\"numTotalTests\": 2}\n")
    );
}

#[test]
fn a_run_id_whose_hash_starts_with_zero_bits_keeps_its_leading_zeros() {
    // The reference library's id for these bytes starts with a zero nibble.
    let id = content_run_id(b"{\"numTotalTests\": 40}\n");

    assert_eq!(id, "0202e3ddd5e44dd139841defcb2986a1");
}

// ------------------------------------------------------------ damaged copies

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// A copy of a valid run file, cut short or with one byte replaced, reads without
    /// panicking, and yields fewer rows only with a diagnostic the intact file does not give.
    /// Spirolo writes the run file itself, so it is read whole: a copy that does not fit is
    /// one `run_file_unreadable` error.
    #[test]
    fn a_damaged_run_file_loses_rows_only_with_a_diagnostic_that_says_so(
        copy in damage::copies(&[RUN_FILE])
    ) {
        let path = ".spirolo/runs/run-1.json";
        let intact = read_run_file(path, copy.intact.as_bytes(), &[]);
        let damaged = read_run_file(path, &copy.bytes, &[]);
        let new = damage::new_diagnostics(&intact.diagnostics, &damaged.diagnostics);
        prop_assert!(
            damaged.runs.len() >= intact.runs.len() || !new.is_empty(),
            "{} rows of {} lost with no diagnostic",
            intact.runs.len() - damaged.runs.len(),
            intact.runs.len()
        );
    }
}
