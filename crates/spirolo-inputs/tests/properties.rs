//! Every public reader of this crate returns for any bytes, without panicking, and reads the
//! same bytes the same way twice. The release build aborts on a panic, so a report that makes
//! a reader panic would end the whole run.
//!
//! Each input is either random bytes or text written in the reader's format with every value
//! drawn at random, so that the cases reach past the first parse error. These inputs are damaged
//! on purpose: most of them are reports no tool would write. The shapes follow the schema each
//! reader declares and the reports written in this crate's other tests.

use std::fmt;

use proptest::prelude::*;
use serde_json::{Map, Value};
use spirolo_inputs::{
    read_junit_xml, read_mutation_report, read_numstat, read_run_file, read_sidecar,
    read_vitest_json, QuarantineFile, RunContext, RunTables,
};
use spirolo_model::{Span, TestCase, TestKind};

/// The bytes a reader is given, shown as an escaped byte string when a case fails.
#[derive(Clone)]
struct Bytes(Vec<u8>);

impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "b\"{}\"", self.0.escape_ascii())
    }
}

/// Up to 4 KiB of random bytes, invalid UTF-8 included.
fn random_bytes() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..4096)
}

/// Random bytes, or, three in four, the bytes `format` writes.
fn bytes(format: impl Strategy<Value = Vec<u8>>) -> impl Strategy<Value = Bytes> {
    prop_oneof![1 => random_bytes(), 3 => format].prop_map(Bytes)
}

/// Up to `len` parts, each a piece of the format or one to three random bytes, end to end.
fn spliced(pieces: &'static [&'static str], len: usize) -> impl Strategy<Value = Vec<u8>> {
    let part = prop_oneof![
        4 => prop::sample::select(pieces).prop_map(|piece| piece.as_bytes().to_vec()),
        1 => prop::collection::vec(any::<u8>(), 1..4),
    ];
    prop::collection::vec(part, 0..len).prop_map(|parts| parts.concat())
}

/// Three in four, one of `pieces` as is, so that a field often holds a value the reader
/// knows; else up to `len` of them [`spliced`].
fn piece(pieces: &'static [&'static str], len: usize) -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        3 => prop::sample::select(pieces).prop_map(|piece| piece.as_bytes().to_vec()),
        1 => spliced(pieces, len),
    ]
}

/// Lines of `git log --numstat`: numstat lines, whose paths mix the rename and quoting syntax,
/// and the commit headers and messages around them.
fn numstat() -> impl Strategy<Value = Vec<u8>> {
    const COUNTS: &[&str] = &[
        "0",
        "1",
        "42",
        "-",
        "18446744073709551615",
        "18446744073709551616",
        " ",
        "x",
    ];
    const PATH: &[&str] = &[
        "src/", "a", "b.ts", "{", "}", " => ", "\"", "\\", "\\t", "é", "//", "\t",
    ];
    const OTHER: &[&str] = &[
        "commit ",
        "0123abc",
        "Author: ",
        "AuthorDate: ",
        "Commit: ",
        "CommitDate: ",
        "Date: ",
        "Merge: ",
        "    ",
        "message",
        "\r",
    ];
    // A path's parts: pieces of the syntax, random bytes, or git's escape for one byte, a
    // backslash and up to three octal digits, drawn so its value can pass a byte. One path in
    // three starts with a quote, as git quotes a path.
    let parts = prop::collection::vec(
        prop_oneof![
            4 => prop::sample::select(PATH).prop_map(|piece| piece.as_bytes().to_vec()),
            1 => prop::collection::vec(any::<u8>(), 1..4),
            1 => "\\\\[0-7]{1,3}".prop_map(String::into_bytes),
        ],
        0..10,
    );
    let path = (prop::bool::weighted(1.0 / 3.0), parts).prop_map(|(quoted, parts)| {
        let quote: &[u8] = if quoted { b"\"" } else { b"" };
        [quote, &parts.concat()].concat()
    });
    let line = prop_oneof![
        3 => (piece(COUNTS, 2), piece(COUNTS, 2), path)
            .prop_map(|fields| <[Vec<u8>; 3]>::from(fields).join(&b'\t')),
        1 => spliced(OTHER, 4),
    ];
    prop::collection::vec(line, 0..48).prop_map(|lines| lines.join(&b'\n'))
}

/// The JSON a reader reads, as a shape [`json`] draws values of.
#[derive(Clone, Copy)]
enum Shape {
    /// An object with these keys, each of them present or not.
    Object(&'static [(&'static str, Self)]),
    /// An object whose keys are made of these pieces, each holding a value of the shape.
    Map(&'static [&'static str], &'static Self),
    /// An array of values of the shape.
    Array(&'static Self),
    /// A string drawn as [`text`] draws it from these pieces.
    Text(&'static [&'static str]),
    /// A number: small, at a bound of the integer types, or a fraction.
    Number,
    /// `true` or `false`.
    Flag,
}

/// Any JSON leaf: null, a flag, a number or a string.
fn leaf() -> BoxedStrategy<Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        number(),
        ".*".prop_map(Value::String),
    ]
    .boxed()
}

/// A JSON number, mostly small so that it falls inside the text it points into.
fn number() -> BoxedStrategy<Value> {
    prop_oneof![
        6 => (0..4_u64).prop_map(Value::from),
        1 => any::<u32>().prop_map(Value::from),
        1 => Just(Value::from(u64::MAX)),
        1 => any::<i64>().prop_map(Value::from),
        1 => any::<f64>().prop_map(Value::from),
    ]
    .boxed()
}

/// A string as JSON can hold it, drawn as [`piece`] draws it.
fn text(pieces: &'static [&'static str], len: usize) -> impl Strategy<Value = String> {
    piece(pieces, len).prop_map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// A value of `shape`; one in fifty is any leaf instead, whatever the shape asks.
fn json(shape: Shape) -> BoxedStrategy<Value> {
    let typed = match shape {
        Shape::Object(fields) => fields
            .iter()
            .map(|&(key, field)| {
                prop::option::weighted(
                    0.97,
                    json(field).prop_map(move |value| (key.to_owned(), value)),
                )
            })
            .collect::<Vec<_>>()
            .prop_map(|fields| Value::Object(fields.into_iter().flatten().collect()))
            .boxed(),
        Shape::Map(keys, field) => prop::collection::vec((text(keys, 3), json(*field)), 0..4)
            .prop_map(|entries| Value::Object(entries.into_iter().collect::<Map<_, _>>()))
            .boxed(),
        Shape::Array(item) => prop::collection::vec(json(*item), 0..5)
            .prop_map(Value::Array)
            .boxed(),
        Shape::Text(pieces) => text(pieces, 8).prop_map(Value::String).boxed(),
        Shape::Number => number(),
        Shape::Flag => any::<bool>().prop_map(Value::Bool).boxed(),
    };
    prop_oneof![49 => typed, 1 => leaf()].boxed()
}

/// The bytes of a JSON document of `shape`, whole or [`cut_short`].
fn json_bytes(shape: Shape) -> impl Strategy<Value = Vec<u8>> {
    cut_short(json(shape).prop_map(|value| serde_json::to_vec(&value).unwrap_or_default()))
}

/// A `document`, whole or, one in four, cut short at any byte.
fn cut_short(document: impl Strategy<Value = Vec<u8>>) -> impl Strategy<Value = Vec<u8>> {
    (
        document,
        prop::bool::weighted(0.25),
        any::<prop::sample::Index>(),
    )
        .prop_map(|(mut bytes, cut, at)| {
            if cut {
                bytes.truncate(at.index(bytes.len() + 1));
            }
            bytes
        })
}

/// Pieces of the in-tree paths the reports name.
const PATHS: &[&str] = &["src/", "a.ts", "a.test.ts", "/", "..", "é"];
/// Pieces of the ids that tie a mutant to the tests that cover and kill it.
const IDS: &[&str] = &["0", "1", "2", "-"];
/// Pieces of a source file a mutant points into.
const SOURCE: &[&str] = &["const a = 1;", "\n", "\r\n", "é", "😀", "\t", ""];

/// A Stryker mutation report (`mutation-testing-report-schema`).
fn mutation_report() -> impl Strategy<Value = Vec<u8>> {
    const POSITION: Shape = Shape::Object(&[("line", Shape::Number), ("column", Shape::Number)]);
    const MUTANT: Shape = Shape::Object(&[
        ("id", Shape::Text(IDS)),
        ("mutatorName", Shape::Text(&["BooleanLiteral"])),
        (
            "location",
            Shape::Object(&[("start", POSITION), ("end", POSITION)]),
        ),
        (
            "status",
            Shape::Text(&[
                "Killed",
                "Survived",
                "NoCoverage",
                "Timeout",
                "RuntimeError",
                "CompileError",
                "Ignored",
                "Pending",
            ]),
        ),
        ("killedBy", Shape::Array(&Shape::Text(IDS))),
        ("coveredBy", Shape::Array(&Shape::Text(IDS))),
    ]);
    const TEST: Shape = Shape::Object(&[
        ("id", Shape::Text(IDS)),
        ("name", Shape::Text(&["a", " ", "b"])),
    ]);
    const REPORT: Shape = Shape::Object(&[
        ("schemaVersion", Shape::Text(&["1", "."])),
        (
            "files",
            Shape::Map(
                PATHS,
                &Shape::Object(&[
                    ("source", Shape::Text(SOURCE)),
                    ("mutants", Shape::Array(&MUTANT)),
                ]),
            ),
        ),
        (
            "testFiles",
            Shape::Map(PATHS, &Shape::Object(&[("tests", Shape::Array(&TEST))])),
        ),
        (
            "framework",
            Shape::Object(&[
                ("name", Shape::Text(&["vitest"])),
                ("version", Shape::Text(&["2", "."])),
            ]),
        ),
        (
            "config",
            Shape::Object(&[
                (
                    "jsonReporter",
                    Shape::Object(&[(
                        "fileName",
                        Shape::Text(&["./", "reports/", "mutation.json"]),
                    )]),
                ),
                ("disableBail", Shape::Flag),
            ]),
        ),
    ]);
    json_bytes(REPORT)
}

/// Pieces of the absolute paths a run report names, under [`context`]'s root or not.
const ABSOLUTE: &[&str] = &["/work/shop", "/", "src/", "a.test.ts", "..", "/work"];
/// Pieces of test titles.
const TITLES: &[&str] = &["a", "b", " > ", ""];

/// A vitest JSON report (the Jest-compatible shape vitest writes).
fn vitest_report() -> impl Strategy<Value = Vec<u8>> {
    const STATUS: &[&str] = &["passed", "failed", "skipped", "pending", "todo", "disabled"];
    const RESULT: Shape = Shape::Object(&[
        ("ancestorTitles", Shape::Array(&Shape::Text(TITLES))),
        ("title", Shape::Text(TITLES)),
        ("status", Shape::Text(STATUS)),
        ("duration", Shape::Number),
        ("failureMessages", Shape::Array(&Shape::Text(&["Error"]))),
    ]);
    const FILE: Shape = Shape::Object(&[
        ("name", Shape::Text(ABSOLUTE)),
        ("status", Shape::Text(STATUS)),
        ("message", Shape::Text(&["Error", ""])),
        ("assertionResults", Shape::Array(&RESULT)),
    ]);
    const REPORT: Shape = Shape::Object(&[
        ("startTime", Shape::Number),
        ("testResults", Shape::Array(&FILE)),
    ]);
    json_bytes(REPORT)
}

/// ` name="value"` with `value` drawn from `values` and escaped for XML, or, one in ten,
/// nothing.
fn attribute(name: &'static str, values: BoxedStrategy<String>) -> impl Strategy<Value = String> {
    prop::option::weighted(0.9, values).prop_map(move |value| {
        value.map_or_else(String::new, |value| {
            let value = value
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('"', "&quot;");
            format!(" {name}=\"{value}\"")
        })
    })
}

/// A suite's `timestamp`: mostly `YYYY-MM-DDTHH:MM:SS.fffZ` with each field in or out of
/// its range, the year at times any 64-bit integer, the fraction at times holding characters
/// other than digits, ASCII or not.
fn timestamp() -> BoxedStrategy<String> {
    let year = prop_oneof![3 => 1969..2101_i64, 1 => any::<i64>()];
    let date = (year, 0..14_u8, 0..33_u8)
        .prop_map(|(year, month, day)| format!("{year:04}-{month:02}-{day:02}"));
    let time = (0..25_u8, 0..61_u8, 0..61_u8)
        .prop_map(|(hour, minute, second)| format!("{hour:02}:{minute:02}:{second:02}"));
    let fraction = prop_oneof![
        prop::sample::select(&["", ".5", ".123", ".1234567", ".x"][..]).prop_map(str::to_owned),
        "\\.[0-9xé😀]{0,4}",
    ];
    let zone = prop::sample::select(&["Z", "", "+01:00"][..]);
    prop_oneof![
        9 => (date, time, fraction, zone)
            .prop_map(|(date, time, fraction, zone)| format!("{date}T{time}{fraction}{zone}")),
        1 => text(&["2026-", "10-01", "T", "10:00", ":00", "Z"], 6),
    ]
    .boxed()
}

/// A `JUnit` XML report, in the shape vitest's `junit` reporter and Maven Surefire write:
/// suites of test cases, each with the children that say how it ended, whole or
/// [`cut_short`].
fn junit_report() -> impl Strategy<Value = Vec<u8>> {
    const NAMES: &[&str] = &["src/a.test.ts", "/work/shop/", "a", "b", " > ", ""];
    const CHILDREN: &[&str] = &[
        "<failure message=\"x\">AssertionError</failure>",
        "<error/>",
        "<skipped/>",
        "<flakyFailure/>",
        "<flakyError/>",
        "<rerunFailure/>",
        "<rerunError/>",
        "<system-out>a</system-out>",
    ];
    let name = || text(NAMES, 4).boxed();
    let time = text(&["0.001", "1.5", "-1", "NaN", "inf", "1e308", "", "x"], 2).boxed();
    let case = (
        attribute("name", name()),
        attribute("classname", name()),
        attribute("time", time),
        prop::collection::vec(prop::sample::select(CHILDREN), 0..3),
    )
        .prop_map(|(name, classname, time, children)| {
            format!(
                "<testcase{name}{classname}{time}>{}</testcase>",
                children.concat()
            )
        });
    let suite = (
        attribute("name", name()),
        attribute("timestamp", timestamp()),
        prop::collection::vec(case, 0..5),
    )
        .prop_map(|(name, timestamp, cases)| {
            format!("<testsuite{name}{timestamp}>{}</testsuite>", cases.concat())
        });
    cut_short(prop::collection::vec(suite, 0..3).prop_map(|suites| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites>{}</testsuites>",
            suites.concat()
        )
        .into_bytes()
    }))
}

/// A run file, as `spirolo flake ingest` writes it into the run ledger.
fn run_file() -> impl Strategy<Value = Vec<u8>> {
    const TEST: Shape = Shape::Object(&[
        ("file", Shape::Text(PATHS)),
        ("title_path", Shape::Array(&Shape::Text(TITLES))),
        ("attempt", Shape::Number),
        (
            "outcome",
            Shape::Text(&["passed", "failed", "skipped", "passed_on_retry"]),
        ),
        ("duration_ms", Shape::Number),
        ("retries", Shape::Number),
    ]);
    const RUN_FILE: Shape = Shape::Object(&[
        ("version", Shape::Number),
        ("run_id", Shape::Text(&["run-1"])),
        ("tree_hash", Shape::Text(&["abc123"])),
        ("condition", Shape::Text(&["idle", "load"])),
        ("started_at_ms", Shape::Number),
        ("report", Shape::Text(&["reports/vitest.json"])),
        ("runner_home", Shape::Text(&["vitest@shop"])),
        ("tests", Shape::Array(&TEST)),
    ]);
    json_bytes(RUN_FILE)
}

/// A `run.json` sidecar, as it sits beside a run's reports.
fn sidecar() -> impl Strategy<Value = Vec<u8>> {
    const HOME: Shape = Shape::Object(&[
        ("home", Shape::Text(&["vitest@shop"])),
        ("runner", Shape::Text(&["vitest", "jest"])),
    ]);
    const SIDECAR: Shape = Shape::Object(&[
        ("tree_hash", Shape::Text(&["abc123"])),
        ("condition", Shape::Text(&["idle", "load"])),
        ("runner_home", Shape::Text(&["vitest@shop"])),
        ("homes", Shape::Array(&HOME)),
    ]);
    json_bytes(SIDECAR)
}

/// A quarantine file, as `spirolo flake quarantine` writes it, with an entry key it does not
/// name.
fn quarantine_file() -> impl Strategy<Value = Vec<u8>> {
    const EVIDENCE: Shape = Shape::Object(&[
        ("tree_hash", Shape::Text(&["abc123"])),
        ("passed", Shape::Number),
        ("failed", Shape::Number),
    ]);
    const ENTRY: Shape = Shape::Object(&[
        ("file", Shape::Text(PATHS)),
        ("test", Shape::Array(&Shape::Text(TITLES))),
        ("tree_hash_first_seen", Shape::Text(&["abc123"])),
        ("added", Shape::Text(&["ledger", "human"])),
        ("reason", Shape::Text(&["flaky on CI"])),
        ("evidence", Shape::Array(&EVIDENCE)),
        ("owner", Shape::Text(&["a person"])),
    ]);
    const FILE: Shape = Shape::Object(&[
        ("version", Shape::Number),
        ("entries", Shape::Array(&ENTRY)),
    ]);
    json_bytes(FILE)
}

/// What the binary knows about the run whose report a reader is given.
fn context() -> RunContext {
    RunContext {
        runner_home: Some("vitest@shop".to_owned()),
        report: "reports/run.json".to_owned(),
        root: "/work/shop".to_owned(),
        run_id: "run-1".to_owned(),
        attempt: 0,
        condition: Some("idle".to_owned()),
        tree_hash: Some("abc123".to_owned()),
    }
}

/// Whether two readings of one run report give the same rows and diagnostics.
fn same(first: &RunTables, second: &RunTables) -> bool {
    first.runs == second.runs && first.diagnostics == second.diagnostics
}

/// Tests the model holds, for the readers to join the rows they read to.
fn test_cases() -> Vec<TestCase> {
    ["a", "b"]
        .into_iter()
        .zip(1..)
        .map(|(title, start)| TestCase {
            file: "src/a.test.ts".to_owned(),
            span: Span::new(start, start + 1),
            framework: Some("vitest".to_owned()),
            title: Some(title.to_owned()),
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
        })
        .collect()
}

proptest! {
    #[test]
    fn read_numstat_returns_on_any_bytes(Bytes(bytes) in bytes(numstat())) {
        prop_assert_eq!(read_numstat("churn.txt", &bytes), read_numstat("churn.txt", &bytes));
    }

    #[test]
    fn read_mutation_report_returns_on_any_bytes(Bytes(bytes) in bytes(mutation_report())) {
        let path = "reports/mutation/mutation.json";
        let [first, second] = [(); 2].map(|()| read_mutation_report(path, &bytes, &test_cases()));
        prop_assert_eq!(first.mutants, second.mutants);
        prop_assert_eq!(first.tests, second.tests);
        prop_assert_eq!(first.reports, second.reports);
        prop_assert_eq!(first.diagnostics, second.diagnostics);
    }

    #[test]
    fn read_vitest_json_returns_on_any_bytes(Bytes(bytes) in bytes(vitest_report())) {
        let [first, second] = [(); 2].map(|()| read_vitest_json(&context(), &bytes, &test_cases()));
        prop_assert!(same(&first, &second), "{first:?} != {second:?}");
    }

    #[test]
    fn read_junit_xml_returns_on_any_bytes(Bytes(bytes) in bytes(junit_report())) {
        let [first, second] = [(); 2].map(|()| read_junit_xml(&context(), &bytes, &test_cases()));
        prop_assert!(same(&first, &second), "{first:?} != {second:?}");
    }

    #[test]
    fn read_run_file_returns_on_any_bytes(Bytes(bytes) in bytes(run_file())) {
        let path = ".spirolo/runs/run-1.json";
        let [first, second] = [(); 2].map(|()| read_run_file(path, &bytes, &test_cases()));
        prop_assert!(same(&first, &second), "{first:?} != {second:?}");
    }

    #[test]
    fn read_sidecar_returns_on_any_bytes(Bytes(bytes) in bytes(sidecar())) {
        prop_assert_eq!(read_sidecar(&bytes), read_sidecar(&bytes));
    }

    #[test]
    fn quarantine_file_parse_returns_on_any_bytes(Bytes(bytes) in bytes(quarantine_file())) {
        prop_assert_eq!(QuarantineFile::parse(&bytes), QuarantineFile::parse(&bytes));
    }
}
