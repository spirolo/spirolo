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
`toHaveBeenCalledTimes(0)` does not. A helper that runs a throwing query also counts when
the test imports it from a module that re-exports it (`export * from './helpers'`).

An element looked up off the render anchors the test when the test uses it in a way that
throws on `null`, before the absence check or after it:

- it is passed to `fireEvent.*`, directly or through a helper that passes it on
  (`fireEvent.mouseDown(container.querySelector('input'))`);
- one of its members is read or called without `?.` (`input.value`, `input!.focus()`).

Both count inside `act`; an async callback of `act` has to be awaited or returned. A use that
may not run does not count: one in a branch, a loop, another callback, a `try` that catches,
or after a possible early `return`. The lookups read are `querySelector`, `querySelectorAll`
and `getElementsBy*` on `document` or on the `container` of a `render*` call, and `queryBy*`
and `queryAllBy*` on `screen` or on what that call returns, with an index for a list. A
function of the test file that only returns such a lookup counts as one. An interaction alone
is no anchor: `userEvent.click` on a missing element does not throw.
Playwright tests and tests with assertions the rule cannot classify are left alone.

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
what the helper was passed.

A lookup counts only when it can find nothing but the render. None counts:

- in a test file that makes nodes by hand (`document.createElement`, `innerHTML = '<p>'`),
  refers to a function that does, directly or through others, or sets a class or an attribute
  on `<html>` or `<body>`;
- on a `container` the test passes to `render`, or may pass, in options that are a name or hold
  a spread;
- on `document` in a hook, before that hook renders;
- by an id on `document`, for a node every document has (`body`, `style`), for a bare `div` or
  `*`, or with a selector that is not a literal.

With Vue's and Svelte's Testing Library, whose `fireEvent` is async, an event counts only when
it is awaited or returned. Writing a member (`input.value = 'a'`), `fireEvent(input, event)`, a
use inside `waitFor` and a helper that reads a member of what it is passed are not read, nor is
an assertion in a helper behind a re-export. Each of these can leave a finding on a test that
would fail on an empty render.

A member of a helper's result, such as `row` in `const { row } = renderGrid()`, is
read as missing after an empty render; only `container`, `baseElement`, an Angular
`nativeElement` and the document's own nodes are known to survive one. A finding is a
reason to inspect the test, not proof that a broken component would pass. Assertions the rule leaves unread can hide a real gap.

## Status and evidence

The recorded verdict is `UNADJUDICATED`. Visibility and gating depend on its measured tier and your severity overrides.
Run `spirolo rule-status` for the table embedded in your installed binary, or
`spirolo explain absence-anchor` for its explanation. Use
`spirolo check --rule absence-anchor --all` to inspect findings outside the default view.

See [rule tiers](../tiers.md), [measurement policy](../rule-visits/README.md),
the [status data](../../corpus/rule-status.json), and the
[detector source](../../crates/spirolo-rules/src/absence_anchor.rs).
