# `orphan-test`

Reports test files that no recognized runner configuration collects, or whose project imports appear to point to missing source.

## What it checks

`never-collected` findings name the collection globs or workspace boundary that
excluded a file. `source-gone` findings point to a missing project import. An import
whose resolution is unknown can produce an undecided result instead, which names the
cause: a `tsconfig.json` that could not be loaded, when no file is at the path, or the
`package.json` that applies to an imported directory, when it is not valid JSON. A
`package.json` above an imported file that is not valid JSON does not stop its import
from resolving.

A test file no runner collects as far as Spirolo can tell is undecided, not a finding, when
a `package.json` above it could not be read: that manifest may name what runs it. The row
names the manifest. The finding stays when a runner configuration or a declared runner sits
nearer the file, unless that manifest is what leaves the file outside the workspace, or may
start Jest with its default patterns and those match the file.

## What to do

Use your runner's own test listing with the same arguments and configuration as CI.
Check whether the file registers tests through another file, belongs to a fixture,
or imports generated output that must be built first. Fix collection or imports
only after confirming the runner has the same problem.

## Limits

Wrapper CLIs, runtime configuration, alternate configuration files and unsupported
runners can collect tests the model misses. Shared test factories and fixture apps
can look like uncollected tests. Build output and platform resolution can look like
missing source. Install dependencies and read module-resolution diagnostics before
acting on a finding.

## Status and evidence

The recorded verdict is `DROPPED`. It is hidden by default and cannot fail a gate, even with a severity override.
Run `spirolo rule-status` for the table embedded in your installed binary, or
`spirolo explain orphan-test` for its explanation. Use
`spirolo check --rule orphan-test --all` to inspect findings outside the default view.

See [rule tiers](../tiers.md), [measurement policy](../rule-visits/README.md),
the [status data](../../corpus/rule-status.json), and the
[detector source](../../crates/spirolo-rules/src/orphan_test.rs).
