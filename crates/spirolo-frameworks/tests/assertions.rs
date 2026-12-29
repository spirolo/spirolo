//! Assertions on a `TestCase`: `expect` chains, `assert*` and `expectTypeOf`, each with
//! its matcher, negation flag and span. Reads only the rows the recogniser returns.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use spirolo_frameworks::VitestJest;
use spirolo_model::{Assertion, FileContext, Language, Recogniser, TestCase, TestKind};

/// Run the recogniser over one TypeScript snippet, as if it were `src/example.test.ts`.
fn recognise(source: &str) -> Vec<TestCase> {
    let allocator = Allocator::default();
    let path = "src/example.test.ts";
    let parsed = Parser::new(&allocator, source, SourceType::from_path(path).unwrap()).parse();
    let file = FileContext {
        path,
        language: Language::TypeScript,
        source,
        program: &parsed.program,
        handler_globs: None,
    };
    VitestJest.recognise(&file)
}

/// The assertions of the first test in a snippet.
fn assertions_of(source: &str) -> Vec<Assertion> {
    recognise(source)
        .into_iter()
        .find(|row| row.kind == TestKind::Test)
        .expect("a test")
        .assertions
}

// ----------------------------------------------------------------- one snapshot per idiom

#[test]
fn expect_to_be() {
    insta::assert_json_snapshot!(recognise(
        "import { it } from 'vitest'\nit('t', () => { expect(result).toBe(42) })\n"
    ));
}

#[test]
fn expect_not_negates() {
    insta::assert_json_snapshot!(recognise(
        "import { it } from 'vitest'\nit('t', () => { expect(value).not.toBe(0) })\n"
    ));
}

#[test]
fn value_less_matcher_carries_no_value() {
    insta::assert_json_snapshot!(recognise(
        "import { it } from 'vitest'\nit('t', () => { expect(value).toBeDefined() })\n"
    ));
}

#[test]
fn resolves_matcher_reads_through() {
    insta::assert_json_snapshot!(recognise(
        "import { it } from 'vitest'\nit('t', async () => { await expect(promise).resolves.toBe(1) })\n"
    ));
}

#[test]
fn assert_style() {
    insta::assert_json_snapshot!(recognise(
        "import { assert } from 'vitest'\nit('t', () => { assert.equal(a, b); assert(ok) })\n"
    ));
}

#[test]
fn expect_type_of() {
    insta::assert_json_snapshot!(recognise(
        "import { it, expectTypeOf } from 'vitest'\nit('t', () => { expectTypeOf(x).toEqualTypeOf<number>() })\n"
    ));
}

#[test]
fn many_expects_in_one_test() {
    insta::assert_json_snapshot!(recognise(
        "import { it } from 'vitest'\n\
         it('t', () => {\n  expect(a).toBe(1)\n  expect(b).not.toEqual(2)\n  expect(c).toBeNull()\n})\n"
    ));
}

#[test]
fn expect_soft_reads_through() {
    insta::assert_json_snapshot!(recognise(
        "import { it, expect } from 'vitest'\nit('t', () => { expect.soft(a).toBe(1) })\n"
    ));
}

#[test]
fn expect_poll_reads_through() {
    insta::assert_json_snapshot!(recognise(
        "import { it, expect } from 'vitest'\nit('t', async () => { await expect.poll(() => x).toBe(1) })\n"
    ));
}

// ------------------------------------------------------------ what the snapshots must hold

#[test]
fn a_soft_or_polled_expect_is_an_assertion_with_its_matcher() {
    let soft = assertions_of(
        "import { it, expect } from 'vitest'\nit('t', () => { expect.soft(a).not.toBe(1) })\n",
    );
    assert_eq!(soft.len(), 1, "expect.soft(x).matcher() is one assertion");
    assert_eq!(soft[0].matcher.as_deref(), Some("toBe"));
    assert_eq!(soft[0].subject.as_deref(), Some("a"));
    assert!(soft[0].negated);

    let polled = assertions_of(
        "import { it, expect } from 'vitest'\nit('t', async () => { await expect.poll(() => x).toBeTruthy() })\n",
    );
    assert_eq!(
        polled.len(),
        1,
        "expect.poll(fn).matcher() is one assertion"
    );
    assert_eq!(polled[0].matcher.as_deref(), Some("toBeTruthy"));
    assert_eq!(polled[0].subject.as_deref(), Some("() => x"));
    assert!(!polled[0].carries_value);

    let element = assertions_of(
        "import { it, expect } from 'vitest'\nit('t', async () => { await expect.element(page.getByText('x')).toBeVisible() })\n",
    );
    assert_eq!(
        element.len(),
        1,
        "expect.element(locator).matcher() is one assertion"
    );
    assert_eq!(element[0].matcher.as_deref(), Some("toBeVisible"));
}

#[test]
fn an_unknown_expect_static_call_is_not_an_assertion() {
    let rows = assertions_of(
        "import { it, expect } from 'vitest'\nit('t', () => { expect.assertions(2); expect.extend({}) })\n",
    );
    assert!(
        rows.is_empty(),
        "expect.assertions / expect.extend configure expect, they assert nothing: {rows:?}"
    );
}

#[test]
fn a_matcher_records_its_name_negation_and_span() {
    let assertions = assertions_of(
        "import { it } from 'vitest'\nit('t', () => { expect(value).not.toBe(0) })\n",
    );

    assert_eq!(assertions.len(), 1);
    let row = &assertions[0];
    assert_eq!(row.matcher.as_deref(), Some("toBe"));
    assert!(row.negated, "the .not is recorded");
    assert!(row.carries_value, "toBe(0) carries a value");
    assert_eq!(row.subject.as_deref(), Some("value"));
    assert!(
        row.span.start > 0 && row.span.end > row.span.start,
        "a real span"
    );
}

#[test]
fn a_second_not_keeps_the_assertion_negated() {
    // `.not` sets a flag on the chain, in Chai and in Vitest: `expect(1).not.not.toBe(1)` fails.
    let assertions = assertions_of(
        "import { it } from 'vitest'\nit('t', () => { expect(v).not.not.toBe(1) })\n",
    );
    assert_eq!(assertions.len(), 1);
    assert!(assertions[0].negated, "two nots negate as one does");
}

#[test]
fn a_value_less_matcher_is_marked_as_carrying_none() {
    let assertions =
        assertions_of("import { it } from 'vitest'\nit('t', () => { expect(v).toBeDefined() })\n");
    assert_eq!(assertions.len(), 1);
    assert!(
        !assertions[0].carries_value,
        "toBeDefined() carries no value"
    );
}

// ------------------------------------------------- the value-less taxonomy, read from source

/// The `carries_value` of the single assertion in `body`, inside one test.
fn carries_value(body: &str) -> bool {
    let assertions = assertions_of(&format!(
        "import {{ it, expect }} from 'vitest'\nit('t', async () => {{ {body} }})\n"
    ));
    assert_eq!(assertions.len(), 1, "one assertion in {body}");
    assertions[0].carries_value
}

#[test]
fn the_unconditional_value_less_set_reads_through() {
    for body in [
        "expect(v).toBeTruthy()",
        "expect(v).toBeDefined()",
        "expect(v).not.toBeNull()",
        "expect(v).not.toBeUndefined()",
        "expect(v).not.toBeFalsy()",
        "expect(f(x)).toBeTruthy()",
        "await expect(promise).resolves.toBeDefined()",
    ] {
        assert!(!carries_value(body), "{body} is value-less");
    }
}

#[test]
fn an_argument_less_matcher_outside_the_set_carries_a_value() {
    // The argument count is not the test: each of these asserts one specific fact.
    for body in [
        "expect(parseJudgeReport({})).toBeNull()",
        "expect(f(x)).toBeUndefined()",
        "expect(f(x)).toBeFalsy()",
        "expect(() => f()).toThrow()",
        "expect(() => f()).not.toThrow()",
        "expect(spy).toHaveBeenCalled()",
        "expect(freeArticleSpy).not.toHaveBeenCalled()",
        "expect(spy).toHaveBeenCalledOnce()",
        "expect(screen.getByText('x')).toBeInTheDocument()",
        "expect(screen.queryByText('x')).not.toBeInTheDocument()",
        "expect(el).toBeVisible()",
        "expect(el).toHaveFocus()",
        "expect(tree).toMatchSnapshot()",
        "expect(v).not.toBeTruthy()",
        "expect(v).not.toBeDefined()",
        "expect(v).toBeCustomMatcher()",
        "expectTypeOf(x).toEqualTypeOf<number>()",
    ] {
        assert!(carries_value(body), "{body} carries a value");
    }
}

#[test]
fn the_absence_idiom_on_a_query_subject_is_value_less() {
    // `queryBy*` returns null for a missing element, so `toBeNull` on it passes whenever the
    // element is absent, whatever else rendered: on `screen`, bare, through `within(...)`, on
    // a render result, and awaited.
    for body in [
        "expect(screen.queryByText('x')).toBeNull()",
        "expect(screen.queryAllByRole('row')).toBeFalsy()",
        "expect(queryByTestId('x')).toBeNull()",
        "expect(queryByLabelText('x')).toBeUndefined()",
        "expect(within(row).queryByText('x')).toBeNull()",
        "expect(view.queryByText('x')).toBeNull()",
        "expect(await screen.queryByText('x')).toBeNull()",
        "expect((screen.queryByText('x'))).toBeNull()",
        "expect(screen.queryByText('x')).toBeTruthy()",
        "expect(screen.queryByText('x')).not.toBeNull()",
    ] {
        assert!(!carries_value(body), "{body} is value-less");
    }
}

#[test]
fn the_absence_idiom_needs_a_real_query_call_as_the_subject() {
    // A query that is not the subject, a query-like name that is not one, and a throwing
    // query all leave `toBeNull` carrying its value.
    for body in [
        "expect(screen.getByText('x')).toBeNull()",
        "expect(screen.findByText('x')).toBeNull()",
        "expect(screen.queryByText).toBeNull()",
        "expect(queryByText).toBeNull()",
        "expect(query('x')).toBeNull()",
        "expect(screen.queryby('x')).toBeNull()",
        "expect(screen.queryByText('x')?.textContent).toBeNull()",
        "expect(f(screen.queryByText('x'))).toBeNull()",
    ] {
        assert!(carries_value(body), "{body} carries a value");
    }
}

#[test]
fn a_bare_assert_and_assert_ok_are_value_less_and_the_rest_carry_a_value() {
    let rows = assertions_of(
        "import { assert } from 'vitest'\nit('t', () => { assert(ok); assert.ok(ok); assert.equal(a, b); assert.isTrue(ok); assert.isNull(x) })\n",
    );
    let read: Vec<(Option<&str>, bool)> = rows
        .iter()
        .map(|row| (row.matcher.as_deref(), row.carries_value))
        .collect();
    assert_eq!(
        read,
        [
            (None, false),
            (Some("ok"), false),
            (Some("equal"), true),
            (Some("isTrue"), true),
            (Some("isNull"), true),
        ]
    );
}

#[test]
fn a_chain_counts_once_at_its_matcher() {
    let assertions = assertions_of(
        "import { it } from 'vitest'\nit('t', () => { expect(a).toEqual([1, 2]) })\n",
    );
    assert_eq!(
        assertions.len(),
        1,
        "the inner expect() call is not a second row"
    );
}

#[test]
fn a_test_with_no_assertions_is_representable() {
    let assertions =
        assertions_of("import { it } from 'vitest'\nit('t', () => { doSomething() })\n");
    assert!(assertions.is_empty(), "zero assertions, not an error");
}

#[test]
fn the_expect_count_is_the_sum_across_tests() {
    let rows = recognise(
        "import { it } from 'vitest'\n\
         it('a', () => { expect(1).toBe(1); expect(2).toBe(2) })\n\
         it('b', () => { expect(3).toBe(3) })\n",
    );
    let total: usize = rows.iter().map(|row| row.assertions.len()).sum();
    assert_eq!(total, 3, "two plus one");
}

// ------------------------------------------------------- the query subject and the argument

/// The one assertion of a test body.
fn assertion(body: &str) -> Assertion {
    let mut assertions = assertions_of(&format!(
        "import {{ it, expect, assert }} from 'vitest'\nit('t', async () => {{ {body} }})\n"
    ));
    assert_eq!(assertions.len(), 1, "one assertion in {body}");
    assertions.remove(0)
}

#[test]
fn a_query_subject_is_recorded_on_the_row() {
    // The fact the value-less table reads is on the row too, so a rule that turns on the
    // absence idiom (`absence-anchor`) does not re-derive it from the subject text.
    for body in [
        "expect(screen.queryByText('x')).toBeNull()",
        "expect(screen.queryAllByRole('row')).toHaveLength(0)",
        "expect(within(row).queryByText('x')).not.toBeTruthy()",
        "expect(await screen.queryByText('x')).toBeFalsy()",
    ] {
        assert!(
            assertion(body).subject_is_query,
            "{body} has a query subject"
        );
    }
    for body in [
        "expect(screen.getByText('x')).toBeInTheDocument()",
        "expect(screen.queryByText).toBeNull()",
        "expect(f(screen.queryByText('x'))).toBeNull()",
        "assert.isNull(screen.queryByText('x'))",
    ] {
        assert!(
            !assertion(body).subject_is_query,
            "{body} has no query subject"
        );
    }
}

#[test]
fn the_matcher_argument_is_recorded_verbatim() {
    // The first matcher argument as written; `None` when the matcher takes none. For an
    // `assert.*` call the expected value is the second argument, the first being the subject.
    let expected = [
        ("expect(x).toBe(42)", Some("42")),
        ("expect(spy).toHaveBeenCalledTimes(0)", Some("0")),
        ("expect(rows).toHaveLength(0)", Some("0")),
        (
            "expect(spy).toHaveBeenCalledWith('a', { b: 1 })",
            Some("'a'"),
        ),
        ("expect(x).toBeNull()", None),
        ("expect(x).not.toBe(y + 1)", Some("y + 1")),
        ("assert.equal(a, b)", Some("b")),
        ("assert.ok(a)", None),
        ("assert(a, 'why')", None),
    ];
    for (body, argument) in expected {
        assert_eq!(
            assertion(body).argument.as_deref(),
            argument,
            "the argument of {body}"
        );
    }
}

/// Whether the one assertion of a test body records an element-read subject.
fn reads_an_element(body: &str) -> bool {
    assertion(body).subject_is_call
}

#[test]
fn an_element_read_through_a_helper_result_or_an_index_is_recorded() {
    // Each subject is nullish after an empty render, so jest-dom's element check throws on
    // it (#52): a name destructured off a call, a member read off a call, and an index
    // into a local bound to a call or into a call itself.
    for body in [
        "const { row } = renderGrid(); expect(row).not.toHaveStyle({ display: 'grid' })",
        "const { row: first } = renderGrid(); expect(first).not.toHaveClass('x')",
        "const { row } = await renderGrid(); expect(row).not.toHaveClass('x')",
        "expect(renderGrid().row).not.toHaveAttribute('span')",
        "expect((await renderGrid()).row).not.toHaveAttribute('span')",
        "const items = container.querySelectorAll('.item'); expect(items[0]).not.toHaveAttribute('data-x')",
        "expect(container.querySelectorAll('.item')[1]).not.toHaveAttribute('data-x')",
        "const items = container.querySelectorAll('.item'); const first = items[0]; expect(first).not.toHaveClass('x')",
        "const row = renderGrid().row; expect(row).not.toHaveClass('x')",
        "const { row } = renderGrid(); expect(row.parentElement).not.toHaveClass('x')",
        "expect(renderGrid().row.parentElement).not.toHaveClass('x')",
        "expect(renderGrid().rows[0]).not.toHaveClass('x')",
        "expect(renderGrid()[`row`]).not.toHaveClass('x')",
        "expect(renderGrid()[`${side}Row`]).not.toHaveClass('x')",
        "expect(renderGrid()[key]).not.toHaveClass('x')",
        "const { ['row']: first } = renderGrid(); expect(first).not.toHaveClass('x')",
        "const { [0]: first } = container.querySelectorAll('.item'); expect(first).not.toHaveClass('x')",
        "expect(document.getElementsByTagName('table')[0]).not.toHaveClass('x')",
        "expect(document.querySelectorAll('body .item')[0]).not.toHaveClass('x')",
        "expect(screen.queryAllByText('body')[0]).not.toHaveClass('x')",
    ] {
        assert!(reads_an_element(body), "{body} reads an element");
    }
}

#[test]
fn a_node_that_survives_an_empty_render_is_no_element_read() {
    // `container` and `baseElement` exist whatever the component renders, so a negated
    // matcher on them holds against an empty render and must stay an absence read.
    for body in [
        "const { container } = render(Grid); expect(container).not.toHaveClass('x')",
        "const { baseElement } = render(Grid); expect(baseElement).not.toHaveClass('x')",
        "const { container: root } = render(Grid); expect(root).not.toHaveClass('x')",
        "const { container, row } = renderGrid(); expect(container).not.toHaveClass('x')",
        "const { getByText, rerender, unmount, debug, asFragment, container } = render(Grid); expect(container).not.toHaveClass('x')",
        // An Angular fixture's host element is there whatever the template renders.
        "const fixture = TestBed.createComponent(Banner); expect(fixture.nativeElement).not.toHaveClass('x')",
        "const { fixture } = await render(Banner); expect(fixture.nativeElement).not.toHaveClass('x')",
        "expect(render(Grid).container).not.toHaveClass('x')",
        "expect(render(Grid).baseElement).not.toHaveClass('x')",
        "expect(render(Grid)['container']).not.toHaveClass('x')",
        "expect(render(Grid)[`container`]).not.toHaveClass('x')",
        "const view = render(Grid); expect(view[`container`]).not.toHaveClass('x')",
        "expect(render(Grid)[('container')]).not.toHaveClass('x')",
        "expect(render(Grid)['container' as const]).not.toHaveClass('x')",
        "expect(render(Grid)[`container` as const]).not.toHaveClass('x')",
        "const { container } = render(Grid); expect(container[0]).not.toHaveClass('x')",
        "expect(document.body).not.toHaveClass('x')",
        "const items = []; expect(items[0]).not.toHaveClass('x')",
        "expect(rows[0]).not.toHaveClass('x')",
        "const { row } = grid; expect(row).not.toHaveClass('x')",
        "const { ['container']: root } = render(Grid); expect(root).not.toHaveClass('x')",
        "const { [`container`]: root } = render(Grid); expect(root).not.toHaveClass('x')",
        "const { [key]: root } = render(Grid); expect(root).not.toHaveClass('x')",
        "expect(getDocument().body).not.toHaveClass('x')",
        "expect(getDocument().head).not.toHaveClass('x')",
        "expect(getDocument().documentElement).not.toHaveClass('x')",
        "const { body } = getDocument(); expect(body).not.toHaveClass('x')",
        "const { head: top } = getDocument(); expect(top).not.toHaveClass('x')",
        "const { documentElement } = getDocument(); expect(documentElement).not.toHaveClass('x')",
    ] {
        assert!(!reads_an_element(body), "{body} reads no element");
    }
}

#[test]
fn an_index_into_a_list_query_for_a_node_there_before_any_render_is_no_element_read() {
    // `getElementsByTagName('body')[0]` and `querySelectorAll('body')[0]` return the
    // document's own `body`, `html` or `head` whatever the component rendered, so a negated
    // matcher on them holds against an empty render and must stay an absence read.
    for body in [
        "expect(document.getElementsByTagName('body')[0]).not.toHaveClass('modal-open')",
        "expect(document.getElementsByTagName('html')[0]).not.toHaveAttribute('data-theme')",
        "expect(document.getElementsByTagName('head')[0]).not.toHaveAttribute('data-x')",
        "expect(document.getElementsByTagName('BODY')[0]).not.toHaveClass('x')",
        "expect(document.querySelectorAll('body')[0]).not.toHaveStyle({ overflow: 'hidden' })",
        "expect(document.querySelectorAll(` html `)[0]).not.toHaveClass('x')",
        "expect((await getDocument()).querySelectorAll('body')[0]).not.toHaveClass('x')",
        "expect((await document.querySelectorAll('body'))[0]).not.toHaveClass('x')",
        "expect((document.getElementsByTagName('body') as HTMLCollection)[0]).not.toHaveClass('x')",
        "expect(document.getElementsByTagName('body' as const)[0]).not.toHaveClass('x')",
        "const bodies = document.querySelectorAll('body'); expect((bodies)[0]).not.toHaveClass('x')",
        "const bodies = document.querySelectorAll('body'); expect(bodies[0]).not.toHaveStyle({ overflow: 'hidden' })",
        "const bodies = document.getElementsByTagName('body'); const first = bodies[0]; expect(first).not.toHaveClass('x')",
        "const { [0]: first } = document.getElementsByTagName('body'); expect(first).not.toHaveClass('x')",
        "expect(document.getElementsByTagName('body')[0].parentElement).not.toHaveClass('x')",
    ] {
        assert!(!reads_an_element(body), "{body} reads no element");
    }
}

// ------------------------------------------------------------------- Chai properties

/// Each assertion of a test body as (matcher, negated, subject), in source order.
fn read(body: &str) -> Vec<(String, bool, String)> {
    assertions_of(&format!(
        "import {{ it }} from 'vitest'\nimport {{ expect }} from 'chai'\nit('t', async () => {{ {body} }})\n"
    ))
    .into_iter()
    .map(|a| (a.matcher.unwrap(), a.negated, a.subject.unwrap()))
    .collect()
}

/// One expected row of [`read`] on the subject `x`.
fn on_x(matcher: &str, negated: bool) -> Vec<(String, bool, String)> {
    vec![(matcher.to_owned(), negated, "x".to_owned())]
}

#[test]
fn a_chai_property_assertion_is_recorded_without_a_call() {
    for (body, matcher, negated) in [
        ("expect(x).to.be.null;", "null", false),
        ("expect(x).to.be.undefined;", "undefined", false),
        ("expect(x).to.exist;", "exist", false),
        ("expect(x).to.not.exist;", "exist", true),
        ("expect(x).not.to.exist;", "exist", true),
        ("expect(x).to.be.ok;", "ok", false),
        ("expect(x).to.be.empty;", "empty", false),
    ] {
        assert_eq!(read(body), on_x(matcher, negated), "{body}");
    }
}

#[test]
fn a_chai_chain_counts_once_whether_it_ends_in_a_property_or_a_call() {
    for (body, matcher, negated) in [
        ("expect(x).to.equal(null);", "equal", false),
        ("expect(x).to.not.equal(null);", "equal", true),
        ("(expect(x).to.equal)(null);", "equal", false),
        ("expect(x).to.exist.and.be.visible;", "visible", false),
        ("expect(x).to.exist.and.equal(y);", "equal", false),
        ("(expect(x).to.exist).and.be.visible;", "visible", false),
        (
            "await waitFor(() => expect(x).to.not.exist);",
            "exist",
            true,
        ),
        ("return expect(x).to.be.rejected;", "rejected", false),
        (
            "(await expect(x).to.be.rejected).message;",
            "rejected",
            false,
        ),
        ("await (async () => expect(x).to.be.null)();", "null", false),
        (
            "expect(x).to.not.be.undefined.and.not.be.null;",
            "null",
            true,
        ),
    ] {
        assert_eq!(read(body), on_x(matcher, negated), "{body}");
    }
}

#[test]
fn a_chain_that_ends_in_a_link_or_an_uncalled_matcher_is_no_assertion() {
    for body in [
        "expect(x).to.be;",
        "expect(x).not;",
        "expect(x).to.have.length;",
        "expect(x).resolves;",
        "expect(x).toBeNull;",
        "expect(x).to.throw;",
        "expect(x).to.not.equal;",
        "expect(x).to.have.text;",
        "expect.anything;",
        "check(x).to.be.null;",
        "x.exist;",
    ] {
        assert_eq!(read(body), [], "{body}");
    }
    assert_eq!(
        read("expect(x).to.be.an('array').that.is.empty;"),
        on_x("an", false),
        "a chain is read up to its first call"
    );
}

/// `to.be.ok` passes against any truthy value, called or not, as `assert.ok(x)` does. Every
/// other Chai property is outside the value-less table, so it carries a value.
#[test]
fn of_the_chai_properties_only_ok_is_value_less() {
    assert!(!carries_value("expect(x).to.be.ok"));
    for body in [
        "expect(x).to.not.be.ok",
        "expect(x).to.exist",
        "expect(x).to.be.null",
        "expect(x).to.be.true",
        "expect(spy).to.have.been.calledOnce",
    ] {
        assert!(carries_value(body), "{body}");
    }
}
