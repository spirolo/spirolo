//! What the Playwright recogniser reads from a spec file: its cases, suites and hooks, how
//! each is skipped, the tags it carries and the hooks that set it up. Each input is a spec
//! file in `fixtures/playwright-recogniser`, and what a test expects of it is what
//! Playwright 1.65.2 itself lists and reports for that file (see the README there).

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use spirolo_frameworks::Playwright;
use spirolo_model::{ContextRef, FileContext, Language, Recogniser, SkipKind, TestCase, TestKind};

/// Run the recogniser over one fixture spec file.
// The test reads its fixture; the crate itself reads no file.
#[allow(clippy::disallowed_methods)]
fn recognise(name: &str) -> Vec<TestCase> {
    let path = format!(
        "{}/tests/fixtures/playwright-recogniser/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = std::fs::read_to_string(&path).expect("a fixture spec");
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, &source, SourceType::from_path(name).unwrap()).parse();
    let file = FileContext {
        path: name,
        language: Language::TypeScript,
        source: &source,
        program: &parsed.program,
        handler_globs: None,
    };
    Playwright.recognise(&file)
}

/// The row titled `title`.
fn row<'a>(rows: &'a [TestCase], title: &str) -> &'a TestCase {
    rows.iter()
        .find(|row| row.title.as_deref() == Some(title))
        .unwrap_or_else(|| panic!("a row titled {title}"))
}

/// Each row's kind and title, in source order.
fn kinds(rows: &[TestCase]) -> Vec<(TestKind, Option<&str>)> {
    rows.iter()
        .map(|row| (row.kind, row.title.as_deref()))
        .collect()
}

#[test]
fn a_skip_fixme_or_fail_definition_is_a_case_carrying_that_modifier() {
    // Playwright lists all three; reports `skipped` with a `skip` and a `fixme` annotation
    // for the first two, and expects the third to fail.
    let rows = recognise("definition-modifiers.spec.ts");
    assert_eq!(
        kinds(&rows),
        [
            (TestKind::Test, Some("skipped")),
            (TestKind::Test, Some("broken")),
            (TestKind::Test, Some("failing")),
        ]
    );
    let skips: Vec<Option<SkipKind>> = rows
        .iter()
        .map(|row| row.skip.as_ref().map(|skip| skip.kind))
        .collect();
    assert_eq!(
        skips,
        [
            Some(SkipKind::Skip),
            Some(SkipKind::Fixme),
            Some(SkipKind::Fails)
        ]
    );
}

#[test]
fn an_only_definition_is_a_case_that_focuses_the_run() {
    // Playwright lists both tests and runs only the focused one.
    let rows = recognise("only.spec.ts");
    assert_eq!(
        row(&rows, "focused").skip.as_ref().map(|skip| skip.kind),
        Some(SkipKind::Only)
    );
    assert_eq!(row(&rows, "left out").skip, None);
}

#[test]
fn a_modifier_called_in_a_case_body_annotates_that_case_with_its_condition_and_reason() {
    // Playwright reports `heavy` slow, and the other three skipped with the reason each
    // gives. A reason built from a substitution is read as no reason: the recogniser quotes
    // only what it does not have to compute (Playwright reports `skipped on linux` here).
    let rows = recognise("conditions.spec.ts");
    let skip = |title| {
        let skip = row(&rows, title).skip.as_ref().expect("an annotation");
        (skip.kind, skip.condition.as_deref(), skip.reason.as_deref())
    };
    assert_eq!(skip("heavy"), (SkipKind::Slow, None, None));
    assert_eq!(
        skip("not on chromium"),
        (
            SkipKind::Skip,
            Some("browserName === 'chromium'"),
            Some("chromium has no such API")
        )
    );
    assert_eq!(
        skip("known broken"),
        (SkipKind::Fixme, Some("true"), Some("see the tracker"))
    );
    assert_eq!(
        skip("computed reason"),
        (SkipKind::Skip, Some("true"), None)
    );
}

#[test]
fn a_case_body_that_calls_two_modifiers_carries_the_first() {
    // Playwright stops the case at its first `test.skip(true, …)` and reports that skip
    // alone: the `fixme` after it is never reached.
    let rows = recognise("conditions.spec.ts");
    let skip = row(&rows, "skipped before it is marked")
        .skip
        .as_ref()
        .expect("an annotation");
    assert_eq!(
        (skip.kind, skip.reason.as_deref()),
        (SkipKind::Skip, Some("not on this branch"))
    );
}

#[test]
fn a_modifier_called_in_a_describe_body_annotates_the_suite() {
    // Playwright reports the suite's one case skipped, with the reason the suite gives,
    // and runs the case outside it.
    let rows = recognise("suite-scope.spec.ts");
    let skip = row(&rows, "admin").skip.as_ref().expect("an annotation");
    assert_eq!(
        (skip.kind, skip.condition.as_deref(), skip.reason.as_deref()),
        (SkipKind::Skip, Some("true"), Some("needs an admin account"))
    );
    assert_eq!(row(&rows, "opens the home page").skip, None);
}

#[test]
fn a_case_carries_the_tags_of_its_tag_option_and_the_at_tokens_of_its_title() {
    // Playwright's JSON report gives the same tags without their `@`: smoke, payments and
    // slow; account twice; none for a lone `@` or a title without one.
    let rows = recognise("tags.spec.ts");
    let tags = |title| row(&rows, title).tags.clone();
    assert_eq!(tags("checkout @smoke"), ["@payments", "@slow", "@smoke"]);
    assert_eq!(tags("profile"), ["@account"]);
    assert_eq!(tags("settings"), ["@account"]);
    assert_eq!(tags("email @ home"), Vec::<String>::new());
    assert_eq!(tags("no tags here"), Vec::<String>::new());
}

#[test]
fn a_case_s_tags_are_sorted_and_each_is_read_once() {
    // Playwright reports the title's tags first, then the option's: auth and smoke, and
    // smoke twice for `search @smoke`. The recogniser reads the tags as a sorted set: the
    // order they are written in and their repeats are left out of the row.
    let rows = recognise("tags.spec.ts");
    let tags = |title| row(&rows, title).tags.clone();
    assert_eq!(tags("login @auth"), ["@auth", "@smoke"]);
    assert_eq!(tags("search @smoke"), ["@smoke"]);
}

#[test]
fn a_serial_describe_is_a_suite_with_the_serial_mode_and_its_cases_carry_no_modifier() {
    // Playwright runs the suite serially: the first case fails, so it skips the second.
    let rows = recognise("serial.spec.ts");
    assert_eq!(row(&rows, "signup flow").kind, TestKind::Suite);
    assert_eq!(row(&rows, "signup flow").modifiers, ["serial"]);
    for title in ["creates the account", "confirms the email"] {
        assert_eq!(row(&rows, title).suite_path, ["signup flow"]);
        assert_eq!(row(&rows, title).modifiers, Vec::<String>::new());
    }
}

#[test]
fn a_parallel_describe_is_a_suite_with_the_parallel_mode_and_a_configure_call_is_no_row() {
    // Playwright lists the suite's two cases, and nothing for `test.describe.configure`.
    let rows = recognise("parallel.spec.ts");
    assert_eq!(
        kinds(&rows),
        [
            (TestKind::Suite, Some("search")),
            (TestKind::Test, Some("finds a page")),
            (TestKind::Test, Some("finds nothing")),
        ]
    );
    assert_eq!(rows[0].modifiers, ["parallel"]);
}

#[test]
fn hooks_are_rows_of_their_own_and_a_case_is_set_up_by_the_before_hooks_only() {
    // Playwright lists the one case and none of the hooks.
    let rows = recognise("hooks.spec.ts");
    assert_eq!(
        kinds(&rows),
        [
            (TestKind::Hook, None),
            (TestKind::Hook, None),
            (TestKind::Hook, None),
            (TestKind::Hook, None),
            (TestKind::Test, Some("runs between the hooks")),
        ]
    );
    assert_eq!(
        rows[4].context,
        [
            ContextRef::Hook { span: rows[0].span },
            ContextRef::Hook { span: rows[1].span },
        ],
        "the beforeAll and the beforeEach, not the afterEach or the afterAll"
    );
}

#[test]
fn a_before_hook_in_a_describe_sets_up_the_cases_of_that_suite_only() {
    // Playwright runs the suite's `beforeEach` before `lists users` and not before the
    // case outside the suite.
    let rows = recognise("suite-scope.spec.ts");
    let hook = rows
        .iter()
        .find(|row| row.kind == TestKind::Hook)
        .expect("the suite's beforeEach");
    assert_eq!(
        row(&rows, "lists users").context,
        [ContextRef::Hook { span: hook.span }]
    );
    assert_eq!(row(&rows, "opens the home page").context, []);
}

#[test]
fn a_case_defined_through_an_extended_test_is_a_case_with_fixtures() {
    // Playwright lists and passes the one case, its `user` fixture set up by `extend`.
    let rows = recognise("fixtures.spec.ts");
    assert_eq!(kinds(&rows), [(TestKind::Test, Some("greets the user"))]);
    assert_eq!(rows[0].modifiers, ["fixtures"]);
}

#[test]
fn an_extend_on_anything_but_a_test_root_defines_no_root() {
    // A zod schema's `extend` and `describe` are not Playwright's: Playwright lists the one
    // case and no suite.
    let rows = recognise("other-extend.spec.ts");
    assert_eq!(kinds(&rows), [(TestKind::Test, Some("parses a user"))]);
}

#[test]
fn a_case_inside_a_function_callback_a_block_or_a_for_of_loop_is_read() {
    // Playwright lists four tests: one in the function-written suite, one in the block, and
    // one per page, two in all, from the loop's single definition.
    let rows = recognise("nesting.spec.ts");
    assert_eq!(
        kinds(&rows),
        [
            (TestKind::Suite, Some("written as a function")),
            (TestKind::Test, Some("inside a function")),
            (TestKind::Test, Some("inside a block")),
            (TestKind::Test, None),
        ]
    );
    let looped: Vec<Option<u32>> = rows[3].loops.iter().map(|each| each.cases).collect();
    assert_eq!(looped, [Some(2)], "defined once per page");
}

#[test]
fn a_file_that_imports_test_from_vitest_is_left_to_the_other_recognisers() {
    // Vitest 3.2.7 runs its one test; Playwright refuses to load the file.
    assert_eq!(recognise("vitest.spec.ts"), []);
}
