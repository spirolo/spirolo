//! What the flake collector reads in a test file: the clock reads it follows into an
//! assertion, the randomness, filesystem, promise and installed-double sites it records, and
//! the guards that neutralise them.
//!
//! Each input is a Vitest test file written for this suite (`tests/fixtures/flake-collector/`,
//! whose README says how it was run).

use std::path::Path;

use spirolo_model::{BuildOptions, FlakeKind, FlakeSite, FlakeSource, Model};

/// The model of the fixture folder.
fn model() -> Model {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/flake-collector");
    Model::build(&root, &BuildOptions::default())
}

/// The sites of `kind` in `file`, in span order.
fn sites(file: &str, kind: FlakeKind) -> Vec<FlakeSite> {
    model()
        .flake_sites
        .into_iter()
        .filter(|site| site.file == file && site.kind == kind)
        .collect()
}

/// The `(line, what, covers)` of each guard in `file`, in span order.
fn guards(file: &str) -> Vec<(u32, String, Vec<FlakeSource>)> {
    model()
        .flake_guards
        .into_iter()
        .filter(|guard| guard.file == file)
        .map(|guard| (guard.span.line, guard.what, guard.covers))
        .collect()
}

/// The `(line, what)` of each site of `kind` in `file`.
fn lines(file: &str, kind: FlakeKind) -> Vec<(u32, String)> {
    sites(file, kind)
        .into_iter()
        .map(|site| (site.span.line, site.what))
        .collect()
}

#[test]
fn a_clock_read_is_followed_through_a_unary_an_await_a_member_a_fallback_and_a_choice() {
    let expected = [
        (10, "new Date()"),
        (12, "new Date()"),
        (16, "Date.now()"),
        (18, "Date.now()"),
        (23, "Date.now()"),
        (25, "Date.now()"),
        (29, "process.hrtime()"),
        (31, "process.hrtime()"),
        (36, "Date.now()"),
        (38, "Date.now()"),
        (42, "performance.now()"),
        (44, "Date.now()"),
        (44, "performance.now()"),
    ];
    assert_eq!(
        lines("clock-forms.test.ts", FlakeKind::WallClock),
        expected.map(|(line, what)| (line, what.to_owned()))
    );
}

#[test]
fn a_calendar_field_expected_through_string_is_a_site_and_one_handed_to_code_after_an_assertion_is_not(
) {
    let calendar: Vec<(u32, bool)> = sites("calendar.test.ts", FlakeKind::WallClock)
        .into_iter()
        .map(|site| (site.span.line, site.calendar))
        .collect();
    assert_eq!(calendar, [(14, true)]);
}

#[test]
fn a_draw_is_an_imported_crypto_function_or_a_faker_chain_and_a_guard_names_its_source() {
    let draws: Vec<(u32, String, FlakeSource)> = sites("random.test.ts", FlakeKind::UnseededRandom)
        .into_iter()
        .map(|site| (site.span.line, site.what, site.source))
        .collect();
    assert_eq!(
        draws,
        [
            (10, "randomUUID()".to_owned(), FlakeSource::Crypto),
            (
                14,
                "allFakers['de'].person.firstName()".to_owned(),
                FlakeSource::Faker
            ),
            (
                19,
                "faker.person.firstName()".to_owned(),
                FlakeSource::Faker
            ),
            (51, "Math.random()".to_owned(), FlakeSource::MathRandom),
        ]
    );
    assert_eq!(
        guards("random.test.ts"),
        [
            (6, "vi.restoreAllMocks()".to_owned(), vec![FlakeSource::Spy]),
            (18, "faker.seed(42)".to_owned(), vec![FlakeSource::Faker]),
            (
                49,
                "Math.random = () => 0.5".to_owned(),
                vec![FlakeSource::MathRandom]
            ),
            (
                52,
                "Math.random = original".to_owned(),
                vec![FlakeSource::MathRandom]
            ),
        ]
    );
}

#[test]
fn a_real_io_site_is_decided_by_what_its_path_is_added_chosen_awaited_or_constructed_from() {
    let io: Vec<(u32, bool, bool)> = sites("paths.test.ts", FlakeKind::RealIo)
        .into_iter()
        .map(|site| (site.span.line, site.decided, site.writes))
        .collect();
    // (line, decided, writes)
    assert_eq!(
        io,
        [
            (34, true, false),
            (35, true, false),
            (41, false, false),
            (42, false, true),
            (48, true, false),
        ]
    );
}

#[test]
fn a_dynamic_import_is_dropped_and_a_chain_handled_before_its_then_is_not() {
    assert_eq!(
        lines("promises.test.ts", FlakeKind::UnawaitedPromise),
        [(14, "import('node:os')".to_owned())]
    );
}
