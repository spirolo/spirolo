//! What the Vitest/Jest recogniser reads from a test file: its cases, suites and
//! benchmarks, how each is skipped or run, the fixtures it carries, and which calls are no
//! case at all. Each input is a file in `fixtures/vitest-recogniser`, and what a test
//! expects of it is what Vitest 4.1.12 itself runs and reports for that file (see the
//! README there).

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use spirolo_frameworks::VitestJest;
use spirolo_model::{FileContext, Language, Recogniser, SkipKind, TestCase, TestKind};

/// Run the recogniser over one fixture file.
// The test reads its fixture; the crate itself reads no file.
#[allow(clippy::disallowed_methods)]
fn recognise(name: &str) -> Vec<TestCase> {
    let path = format!(
        "{}/tests/fixtures/vitest-recogniser/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = std::fs::read_to_string(&path).expect("a fixture file");
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, &source, SourceType::from_path(name).unwrap()).parse();
    let file = FileContext {
        path: name,
        language: Language::TypeScript,
        source: &source,
        program: &parsed.program,
        handler_globs: None,
    };
    VitestJest.recognise(&file)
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
fn a_fails_or_run_if_definition_carries_that_modifier_and_its_condition() {
    // Vitest reports `expected to fail` passed, as its assertion fails, and skips
    // `on windows only` on any other platform.
    let rows = recognise("modifiers.test.ts");
    let skip = |title| {
        let skip = row(&rows, title).skip.as_ref().expect("a modifier");
        (skip.kind, skip.condition.as_deref())
    };
    assert_eq!(skip("expected to fail"), (SkipKind::Fails, None));
    assert_eq!(
        skip("on windows only"),
        (SkipKind::RunIf, Some("process.platform === 'win32'"))
    );
}

#[test]
fn a_concurrent_suite_and_a_sequential_case_carry_their_mode() {
    // Vitest runs the suite's first two cases at once (the first waits for the second) and
    // the sequential case after both: all three pass, and each fails without its modifier.
    // A row carries the modifiers written on its own call, so the suite's mode is on the
    // suite's row and not on its cases.
    let rows = recognise("modifiers.test.ts");
    let modifiers = |title| row(&rows, title).modifiers.clone();
    assert_eq!(modifiers("checkout"), ["concurrent"]);
    assert_eq!(modifiers("waits for the next case"), Vec::<String>::new());
    assert_eq!(modifiers("runs once both are done"), ["sequential"]);
}

#[test]
fn a_case_defined_through_an_extended_test_carries_fixtures_in_a_file_or_a_suite() {
    // Vitest runs both cases with their fixture: `ada` for the first, `true` for the second.
    let rows = recognise("extend.test.ts");
    assert_eq!(
        kinds(&rows),
        [
            (TestKind::Test, Some("reads the file fixture")),
            (TestKind::Suite, Some("admin pages")),
            (TestKind::Test, Some("reads the suite fixture")),
        ]
    );
    assert_eq!(row(&rows, "reads the file fixture").modifiers, ["fixtures"]);
    assert_eq!(
        row(&rows, "reads the suite fixture").modifiers,
        ["fixtures"]
    );
}

#[test]
fn an_extend_on_anything_but_a_test_defines_no_case() {
    // Vitest runs one test: `defaults.extend(…)` builds a settings object, and reading it
    // at the top of the file defines nothing.
    let rows = recognise("other-extend.test.ts");
    assert_eq!(
        kinds(&rows),
        [(TestKind::Test, Some("reads the extended settings"))]
    );
}

#[test]
fn a_call_on_a_local_binding_named_test_defines_no_case() {
    // Vitest runs the file's two tests and nothing else: a `const`, a nested function, a
    // parameter and a `for … in` key named `test` each shadow the runner's `test`.
    let rows = recognise("shadowing.test.ts");
    assert_eq!(
        kinds(&rows),
        [
            (TestKind::Test, Some("runs a workflow")),
            (TestKind::Test, Some("checks a slug")),
        ]
    );
}

#[test]
fn a_case_defined_in_a_for_in_loop_is_read() {
    // Vitest runs it once per key, `allows the free plan` and `allows the team plan`. Its
    // title is built from a substitution, so the recogniser reads no title.
    let rows = recognise("for-in.test.ts");
    assert_eq!(kinds(&rows), [(TestKind::Test, None)]);
}

#[test]
fn a_case_in_the_callback_of_a_helper_s_mock_method_is_read() {
    // Only a `vi.mock` / `jest.mock` factory runs outside the suite. A helper of the
    // project's own that happens to be called `mock` runs its callback where it is called,
    // and Vitest runs the case defined there.
    let rows = recognise("helper-mock.test.ts");
    assert_eq!(
        kinds(&rows),
        [(TestKind::Test, Some("defined through a helper"))]
    );
}

#[test]
fn a_renamed_import_of_test_or_describe_defines_cases_under_its_local_name() {
    // Vitest runs `a check` in the suite `a group`, whether the imported name is written
    // as an identifier (`describe as group`) or as a string (`'test' as check`).
    let rows = recognise("aliases.test.ts");
    assert_eq!(
        kinds(&rows),
        [
            (TestKind::Suite, Some("a group")),
            (TestKind::Test, Some("a check")),
        ]
    );
    assert_eq!(row(&rows, "a check").suite_path, ["a group"]);
}

#[test]
fn a_bench_call_is_a_benchmark() {
    // `vitest bench` runs one benchmark, `sorts a hundred numbers`.
    let rows = recognise("sorting.bench.ts");
    assert_eq!(
        kinds(&rows),
        [(TestKind::Benchmark, Some("sorts a hundred numbers"))]
    );
}

#[test]
fn a_skip_todo_or_skip_if_definition_carries_that_modifier() {
    // Vitest reports `not run` and `skipped off windows` skipped (off Windows) and
    // `written later` as a todo.
    let rows = recognise("skips.test.ts");
    let skip = |title| {
        let skip = row(&rows, title).skip.as_ref().expect("a modifier");
        (skip.kind, skip.condition.as_deref())
    };
    assert_eq!(skip("not run"), (SkipKind::Skip, None));
    assert_eq!(skip("written later"), (SkipKind::Todo, None));
    assert_eq!(
        skip("skipped off windows"),
        (SkipKind::SkipIf, Some("process.platform !== 'win32'"))
    );
}

#[test]
fn an_only_definition_is_a_case_that_focuses_the_run() {
    // Vitest runs `focused` and skips `left out`. A row's skip is the modifier written on
    // its own call, so only `focused` carries one.
    let rows = recognise("only.test.ts");
    assert_eq!(
        row(&rows, "focused").skip.as_ref().map(|skip| skip.kind),
        Some(SkipKind::Only)
    );
    assert_eq!(row(&rows, "left out").skip, None);
}

#[test]
fn a_case_inside_a_function_expression_callback_is_read() {
    // Vitest runs `reads its callback` in the suite `written with function expressions`.
    let rows = recognise("function-callbacks.test.ts");
    assert_eq!(
        kinds(&rows),
        [
            (TestKind::Suite, Some("written with function expressions")),
            (TestKind::Test, Some("reads its callback")),
        ]
    );
}

#[test]
fn a_call_on_a_function_the_module_declares_under_a_runner_name_defines_no_case() {
    // Vitest runs the one `it`: the module's own `test`, `describe`, `suite` and `bench`
    // (a declaration, an arrow, a function expression and a typed arrow) are helpers it
    // calls, not the runner's vocabulary.
    let rows = recognise("module-helpers.test.ts");
    assert_eq!(
        kinds(&rows),
        [(TestKind::Test, Some("reads the module helpers"))]
    );
}

#[test]
fn a_default_or_namespace_import_under_a_runner_name_defines_no_case() {
    // Vitest runs the one `it`: `describe`, a default import, and `test`, a namespace
    // import, are the project's own helpers.
    let rows = recognise("imported-helpers.test.ts");
    assert_eq!(
        kinds(&rows),
        [(TestKind::Test, Some("reads the imported helpers"))]
    );
}

#[test]
fn a_file_that_imports_test_from_playwright_is_left_to_the_playwright_recogniser() {
    // Playwright lists `checkout › adds an item`; Vitest refuses to run the file
    // ("Playwright Test did not expect test.describe() to be called here").
    let rows = recognise("playwright.spec.ts");
    assert_eq!(kinds(&rows), []);
}
