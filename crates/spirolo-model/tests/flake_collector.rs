//! What the flake collector reads in a test file: the clock reads it follows into an
//! assertion, the randomness, filesystem, promise and installed-double sites it records, and
//! the guards that neutralise them.
//!
//! Each input is a Vitest test file written for this suite (`tests/fixtures/flake-collector/`,
//! whose README says how it was run).

use std::path::Path;

use spirolo_model::{BuildOptions, FlakeKind, FlakeSite, Model};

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
