# `absence-anchor`

Looks for render tests that check only absence, without a recognized assertion that the render produced anything.

## What it checks

The rule recognizes absence checks such as `queryBy*(...).toBeNull()`,
`not.toBeInTheDocument()` and `toBeEmptyDOMElement()`. A positive DOM assertion,
a throwing Testing Library query, or a recognized nonzero spy-call assertion can
anchor the test. Throwing queries in enclosing hooks and supported helpers count.
A call to a named helper, in the test file or in a module it imports, anchors the
test when the helper's own body holds an assertion that would anchor it inline, such
as `expect(spy).toHaveBeenLastCalledWith(data)` or a positive `toBeInTheDocument()`.
A helper that holds only absence checks, `not.toHaveBeenCalled()` or
`toHaveBeenCalledTimes(0)` does not. An interaction alone is no anchor:
`userEvent.click` on a missing element does not throw.
Playwright tests and tests with assertions the rule cannot classify are left alone.

Chai assertions are read too. On a `queryBy*` or `queryAllBy*` call, `to.equal(null)`,
`to.be.null`, `to.not.exist` and `to.have.length(0)` are absence checks. `to.exist`,
`to.not.equal(null)` and `to.not.be.null` on an element read off the render anchor the
test, and so does a plain chai-dom assertion such as `to.have.text('Offers')` or
`to.be.visible`. Any other Chai assertion is one the rule cannot classify, a plugin's
property such as `to.have.been.calledOnce` included.

Most negated jest-dom matchers still require an element: `not.toHaveClass()` or
`not.toHaveAttribute()` throws on a missing subject. So does a plain
`toBeEmptyDOMElement()`. Calls, optional call chains, nullable child properties such
as `container.firstChild`, members and indexes read off those (`renderGrid().row`,
`items[0]`), and locals bound to those reads or destructured from them
(`const { row } = renderGrid()`) count as anchors for these matchers:
`expect(container.querySelector('button')).toBeEmptyDOMElement()` fails when nothing
rendered. A `container` or `baseElement` taken from a render result survives an empty
render, so `expect(container).toBeEmptyDOMElement()` or a negated matcher on it, like
one on `document.body`, remains an absence check. So does one on an index into a list
query for the document's own nodes, such as
`document.getElementsByTagName('body')[0]` or `document.querySelectorAll('html')[0]`.
`not.toBeInTheDocument()` accepts a missing element and remains an absence check on
any subject.

## What to do

Check whether an empty render would satisfy the test. If the component should render
content, assert that expected content is present before checking what is absent.
Keep the absence assertion: it may still test useful behavior.
If an empty render is intentional, inspect the render setup and error handling
instead; there may be no content to assert as present.

## Limits

An empty render can be the intended result. The rule cannot infer that intent from
props. It can also miss anchors expressed through unsupported helpers or property
accesses. Helpers are matched by name, and an assertion anywhere in a helper's body
counts, even in a branch the test never takes. A negated jest-dom matcher in a helper,
such as `not.toHaveClass()`, is read as an absence check, since the rule does not know
what the helper was passed. A member of a helper's result, such as `row` in `const { row } = renderGrid()`, is
read as missing after an empty render; only `container`, `baseElement`, an Angular
`nativeElement` and the document's own nodes are known to survive one. A finding is a reason to inspect the test, not proof that a
broken component would pass. Assertions the rule leaves unread can hide a real gap.

A test that fails on an empty render without a query or an assertion is still reported: one
that reads a member of a missing element (`row.focus()`), calls a store the render was to
set (`store!.set(…)`), or passes a missing element to `fireEvent`, directly or through a
helper. A throwing query in a helper reached through a module that re-exports it is not
seen either. In a hook, a Chai chain is read by its last assertion only, so
`to.exist.and.not.have.class('wide')` in a `beforeEach` does not anchor the tests under it.

## Status and evidence

The recorded verdict is `UNADJUDICATED`. Visibility and gating depend on its measured tier and your severity overrides.
Run `spirolo rule-status` for the table embedded in your installed binary, or
`spirolo explain absence-anchor` for its explanation. Use
`spirolo check --rule absence-anchor --all` to inspect findings outside the default view.

The recorded measurement was made on suites that use Jest-style matchers. The rows that
Chai assertions add are not part of it. On the 59 projects of the measurement set they are
19 rows, all in one project and all from `to.equal(null)` or `to.have.length(0)`. Each was
read against its source, asking whether the test would still pass after an empty render: 18
are true, 1 is false (a missing element passed to `fireEvent` by a helper), none is
undecided. No row there comes from a Chai property such as `to.be.null` or `to.not.exist`.
In one more public suite, outside the set, 49 rows were read: 36 true, 11 false, 2 undecided.
All 11 false rows are of the kinds listed under Limits.

See [rule tiers](../tiers.md), [measurement policy](../rule-visits/README.md),
the [status data](../../corpus/rule-status.json), and the
[detector source](../../crates/spirolo-rules/src/absence_anchor.rs).
