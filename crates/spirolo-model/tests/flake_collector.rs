//! What the flake collector reads in a test file: the clock reads it follows into an
//! assertion, the randomness, filesystem, promise and installed-double sites it records, and
//! the guards that neutralise them.
//!
//! Each input is a test file written for this suite (`tests/fixtures/flake-collector/`, whose
//! README says how it was run): Vitest files, and one Playwright spec.

use std::path::Path;

use spirolo_model::{BuildOptions, FlakeKind, FlakeSite, FlakeSource, Hook, Model};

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
            (
                58,
                "globalThis.crypto.randomUUID()".to_owned(),
                FlakeSource::Crypto
            ),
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

#[test]
fn a_runner_install_names_what_it_replaces_and_only_the_runner_s_calls_put_it_back() {
    let installs: Vec<(u32, FlakeSource, Option<String>)> =
        sites("restores.test.ts", FlakeKind::MissingRestore)
            .into_iter()
            .map(|site| (site.span.line, site.source, site.target))
            .collect();
    assert_eq!(
        installs,
        [
            (48, FlakeSource::GlobalStub, Some("fetch".to_owned())),
            (49, FlakeSource::EnvStub, None),
            (57, FlakeSource::Spy, None),
            (60, FlakeSource::FakeTimers, None),
            (63, FlakeSource::GlobalStub, Some("crypto".to_owned())),
            (84, FlakeSource::GlobalStub, Some("Request".to_owned())),
        ]
    );
    let guards: Vec<(u32, Vec<FlakeSource>, Option<String>)> = model()
        .flake_guards
        .into_iter()
        .filter(|guard| guard.file == "restores.test.ts")
        .map(|guard| (guard.span.line, guard.covers, guard.target))
        .collect();
    assert_eq!(
        guards,
        [
            (43, vec![FlakeSource::GlobalStub], Some("fetch".to_owned())),
            (44, vec![FlakeSource::EnvStub], None),
            (59, vec![FlakeSource::Spy], None),
            (60, vec![FlakeSource::Clock, FlakeSource::Timer], None),
            (61, vec![FlakeSource::Clock], None),
            (62, vec![FlakeSource::FakeTimers], None),
            (63, vec![FlakeSource::Crypto], None),
            (64, vec![FlakeSource::GlobalStub], None),
            (65, vec![FlakeSource::Spy], None),
            (86, vec![FlakeSource::GlobalStub], None),
        ]
    );
}

#[test]
fn a_page_clock_install_or_fixed_time_is_a_clock_guard() {
    assert_eq!(
        guards("clock.spec.ts"),
        [
            (
                4,
                "page.clock.install({ time: new Date('2024-02-02T08:00:00') }…".to_owned(),
                vec![FlakeSource::Clock, FlakeSource::Timer]
            ),
            (
                5,
                "page.clock.setFixedTime(new Date('2024-02-02T10:00:00'))".to_owned(),
                vec![FlakeSource::Clock]
            ),
        ]
    );
}

#[test]
fn a_runner_mock_of_the_file_system_or_crypto_is_a_guard_and_one_of_another_module_is_not() {
    assert_eq!(
        guards("mocks.test.ts"),
        [
            (5, "vi.mock('node:fs')".to_owned(), vec![FlakeSource::Fs]),
            (
                14,
                "vi.doMock('node:crypto')".to_owned(),
                vec![FlakeSource::Crypto]
            ),
        ]
    );
}

#[test]
fn a_site_in_a_hook_is_undecided_only_where_a_declared_function_registers_the_hook() {
    let decided: Vec<(u32, bool)> = sites("hooks.test.ts", FlakeKind::MissingRestore)
        .into_iter()
        .map(|site| (site.span.line, site.decided))
        .collect();
    assert_eq!(
        decided,
        [
            (12, false),
            (22, true),
            (36, false),
            (41, false),
            (56, true),
            (63, true)
        ]
    );
}

#[test]
fn a_hook_function_is_declared_at_module_scope_and_a_test_s_function_of_its_name_is_not() {
    let hooks: Vec<(u32, Option<Hook>)> = sites("hooks.test.ts", FlakeKind::MissingRestore)
        .into_iter()
        .map(|site| (site.span.line, site.hook))
        .collect();
    let before_each = Some(Hook::BeforeEach);
    assert_eq!(
        hooks,
        [
            (12, before_each),
            (22, before_each),
            (36, before_each),
            (41, before_each),
            (56, before_each),
            (63, None)
        ]
    );
}
