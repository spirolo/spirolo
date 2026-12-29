# `fail-closed-setup`

Looks for test setup that may let console errors, unhandled mock requests or leftover mocks pass unnoticed.

## What it checks

For Jest and Vitest configurations, the rule checks for a console guard and mock
restoration. When a mock server is present, it also checks for a shared server and
an error on unhandled requests. Shared presets can produce a single finding for
the packages that inherit them.

Recognized console guards throw on console errors or warnings, use a fail-on-console
package, or record console calls and throw from a hook. Mock restoration can come
from `restoreMocks: true` or `restoreAllMocks()` in `afterEach`. Restoring only in
`afterAll` does not count. A configuration the reader cannot resolve, or one that
lists a setup file by a relative or `<rootDir>` path the reader does not read,
produces an undecided result instead of a list of missing safeguards. Configurations that
collect no tests are skipped.

The reader does not follow a spread (`...shared`), and what a spread supplies is not
known. A key written after the last spread of its object cannot be replaced by it, so a
safeguard found there counts as set: `restoreMocks: true`, or a setup file that guards.
When every safeguard is found that way the configuration is decided, as it is without the
spread. The others, and those written before a spread, give one undecided result that lists
them in `undecided`. A spread written after `test: { ... }` in a Vitest configuration may
replace the whole object. In a Jest configuration, a `<rootDir>` setup file counts only
when `rootDir` is also written after the last spread, since the spread may set it.
What a spread adds under a key the configuration does not write is not checked: `projects`
that do not inherit the safeguards, or a setup file that starts a mock server.

Setup files are read from the paths the configuration lists, exactly as written. A
relative path is read from the directory of the configuration, also when a Jest
configuration sets `rootDir` to another directory. In a Jest path, `<rootDir>` is the
`rootDir` the configuration sets, or the directory of the configuration when it sets
none. A shared configuration that a package configuration `require`s and that sets
`rootDir: __dirname` sets the directory of the shared file, where Node evaluates
`__dirname`. When that directory is outside the analysed one, a `<rootDir>` setup file
is not read and the configuration is undecided on it. A path written without its
extension (`./jest.setup`) and a file outside the analysed directory are not read. A
setup file named as a package, or as a module inside one (`jest-extended/all`), is not
opened, and the configuration is judged on the files that are. So is a path through
`node_modules` (`<rootDir>/node_modules/regenerator-runtime/runtime`) that is not there:
it is read when it is installed under that name, and otherwise passed over.

A Jest `preset` is followed when it resolves inside the analysed directory, in the
workspace or under `node_modules`, and is read whole: an object literal whose setup
files are literal paths, `path.join(__dirname, ...)` or `require.resolve('./setup.js')`.
A safeguard the preset sets then counts as set. When the preset does not resolve,
resolves outside the analysed directory, is read only in part (`ts-jest` exports a
`require`), is not a string literal, is named by an entry of `projects`, sets up its
tests in `projects` objects of its own, or lists by path a setup file that is not read,
a safeguard the configuration shows itself stays decided. The others give one undecided
result: `unread` names the preset, and `undecided` lists the safeguards. A safeguard
missing from an installed preset is reported at your configuration, not at the installed
file.

## What to do

Inspect the named setup file and its inherited configuration. Add the missing guard
if it fits your suite. Tests that intentionally log errors should make that expectation
explicit and restore their mocks afterward.

If the rows come from examples or fixtures, list those paths in a `.ignore` file at the
root of the project: see [Leaving paths out](../../README.md#leaving-paths-out).

## Limits

Custom wrappers and dynamically built setup can escape recognition. A finding does
not prove that a test passed incorrectly, and the absence of findings does not prove
that every setup path fails on errors. Check which configuration CI actually loads.

## Status and evidence

The recorded verdict is `UNADJUDICATED`. Visibility and gating depend on its measured tier and your severity overrides.
Run `spirolo rule-status` for the table embedded in your installed binary, or
`spirolo explain fail-closed-setup` for its explanation. Use
`spirolo check --rule fail-closed-setup --all` to inspect findings outside the default view.

See [rule tiers](../tiers.md), [measurement policy](../rule-visits/README.md),
the [status data](../../corpus/rule-status.json), and the
[detector source](../../crates/spirolo-rules/src/fail_closed_setup.rs).
