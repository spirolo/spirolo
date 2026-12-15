# `dead-skip`

Lists skipped and focused tests, and reports unconditional skips without a nearby issue reference.

## What it checks

Unconditional `skip`, `todo` and `fixme` definitions need an issue reference in the
title, reason or adjacent comments. The reader checks a trailing comment, a comment
between the opening parenthesis and the title, and up to three comment lines above
the call, stopping at a blank or code line. In Vitest and
Jest files it reads the comments of the `describe` directly around the skip the same
way, so one link above a `describe` covers the skips written in it. Issue numbers,
issue and pull-request URLs, merge-request URLs and ticket keys are recognized.
A word with the shape of a ticket key whose letters before the hyphen are `UTF`,
`ISO`, `SHA`, `TS`, `ES` or `RFC` names an encoding, a standard, a hash, a compiler
code or a language version (`UTF-8`, `TS-2345`), so it is not read as a ticket.
A tracker key with one of these prefixes (`TS-12`) is not read either.

Environment-dependent skips are reported separately. Focused tests using `only`
are also reported. Every skip site has an informational inventory row.

## What to do

For an unfinished test, link the work needed to restore it. Remove accidental focus
before committing. Keep intentional environment gates, but check that the intended
CI job enables them.

## Limits

A linked issue is evidence of intent, not proof that a skip is still justified or
that the issue remains open. Comments inside a test body are not read. A link above
a `describe` covers only the skips directly in it, not those in a nested `describe`,
and a Playwright `test.describe` passes nothing down. Conditional
in-body skips can be left alone when their guard cannot be understood. The rule
does not run skipped tests or determine whether they would pass.

## Status and evidence

The recorded verdict is `INSUFFICIENT`. Visibility and gating depend on its measured tier and your severity overrides.
Run `spirolo rule-status` for the table embedded in your installed binary, or
`spirolo explain dead-skip` for its explanation. Use
`spirolo check --rule dead-skip --all` to inspect findings outside the default view.

See [rule tiers](../tiers.md), [measurement policy](../rule-visits/README.md),
the [status data](../../corpus/rule-status.json), and the
[detector source](../../crates/spirolo-rules/src/dead_skip.rs).
