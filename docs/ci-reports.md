# CI reports

`spirolo check`, `audit`, `gate`, `hygiene` and `flake` accept two CI formats:

```sh
spirolo check --format markdown >> "$GITHUB_STEP_SUMMARY"
spirolo check --format github-annotations
```

Both formats, like every `check` format, carry by default the findings of proven rules
(status PASS) and of advisory rules (unproven, with at least 15 decided rows and shown
precision of at least 0.80 in the embedded status table). Experimental findings also
appear when an applicable `warn` or `error` override enables them. Otherwise they
need `--all`, as do FAIL and DROPPED findings. See
[rule tiers](tiers.md) for overrides and their effect on the exit code.

Every finding carries its rule's status, the rule's verdict in the embedded status table:
`PASS`, `UNADJUDICATED`, `INSUFFICIENT`, `SKIPPED`, `UNMEASURED`, `FAIL` or `DROPPED`.
`--format json` gives it as `rule_status` on each finding, SARIF as `properties.ruleStatus`
on each result, and `--agent` as the second column of each finding row (`rule`, status,
severity, location, message). SARIF maps the finding's severity to `note`, `warning`
or `error`. An applicable severity override changes that level without changing the
rule's status.

Markdown prints the embedded rule-status table, including measured precision and its
95% interval, followed by findings from proven rules. Findings from unproven rules appear in
a collapsed info section even when the user overrides their severity. Each findings table
and the info section's per-rule counts give the rule's status beside the rule. Each row retains
its actual severity and outcome; a listing or an undecided row remains labelled that way.
Project-wide rows say `project`. Source text is escaped so paths and messages cannot break
the table or insert HTML.

GitHub annotations print one workflow command per decided finding, in the same order as
JSON, at the finding's severity: `::notice` for info, `::warning` for warn and `::error`
for error, including applicable severity overrides. Each title is the rule and its
recorded status, such as `dead-skip (INSUFFICIENT)`. At most ten annotations of each
level are printed, as capped by the report renderer. A final plain log line counts decided
findings, emitted annotations and omitted findings. Listing and undecided rows do not become
annotations. Project-wide annotations omit the optional file and line properties. Percent
signs and newlines are escaped in messages; colons and commas are also escaped in properties.

Both formats use the same baseline-filtered findings and exit code as the other check
formats. Choosing an output format does not change which rules run or gate the command.
`spirolo list` retains its graph formats: human, JSON, SARIF and agent.

## JSON without the model tables

`--format json` prints the findings beside the whole model Spirolo read: every module with its
imports and exports, every test case with its assertions, and more. On a large repository the
model is almost all of the output. A job that needs only the result asks for less:

```sh
spirolo check --format json --findings-only > spirolo.json
```

The document then has four keys, each exactly as the whole document gives it:

- `schema_version`, the same number: a key that is present means the same in both;
- `findings`, every row with all its fields;
- `diagnostics`, what Spirolo could not read or decide;
- `gates`, one row per configuration file that can fail the build.

The option changes neither which findings are printed nor the exit code. The family commands
take it too. With any other format it is an error, and the command exits 2.

## When files cannot be read

A file Spirolo cannot read is left out of every rule: one the parser stops on, one written
in a dialect or language it does not read (Flow, CoffeeScript), one that is not UTF-8 or
cannot be opened. A file with an error the parser reads past keeps its facts and is not
one of these. So that such a run is not taken for a clean one, the human report says so
under its health line: how many files of how many, the first three with the reason and,
when the parser gave one, the line, then a count of the rest.

```
! 2 of 40 files could not be read: nothing in them was checked
  src/add.js:1 Flow is not supported
  src/legacy/menu.js:14 Unexpected token
```

The agent view prints one row per such file or directory before its findings, in the shape
`spirolo list --agent` gives a diagnostic: `diagnostic`, severity, code, file, message.
`--format json` carries the same facts in `diagnostics`.

The markdown report opens with the same count and the same three files, in a table.

The grade says what it covers. When some files were not read, the health line of the human
report counts the files that were: `Health B (78) on 38 of 40 files`. When some files were not
read and the others hold no test, there is nothing to grade, and both the human and the
markdown report say so:

```
Health not graded: no test found in the files that were read
```

A test file that imports its runner (`vitest`, `vite-plus/test`, `@jest/globals`,
`@playwright/test` or a Playwright component-testing package) is recognised in a workspace
package whose `package.json` could not be read. When a test file was read, no test counts, and
only a `package.json` that could not be read could say whether that file runs, the reason is
that manifest:

```
Health not graded: the package.json above a test file could not be read, so whether that test runs is not known
```

The score itself is computed from the findings in the files that were read, and so are the rule
sections, so they can move either way: the findings of an unread file are gone, and the files it
tested can look untested. An unread test file still counts among the test files the score divides
by. The exit code does not change: a run where no file could be read still exits 0.
The SARIF and annotation formats do not carry the warning. A family command (`spirolo audit`)
prints the warning and its own part of the score, without the count of files covered.

A configuration or data file is named and counted among these files when it cannot be read or
parsed: a `package.json`, `jest.config.json`, `stryker.conf.json` or `stryker.config.json`, and
a CI workflow Spirolo cannot read. One that was read is not in the total, so the total can be
higher than the files the first line of the report counts.

A file whose path is not UTF-8 is not read either. Every view names it with the bytes that are
not UTF-8 escaped, `src/a\xe9.test.js`, and its code in JSON is `path_not_utf8`.

A directory Spirolo cannot open is named once, with the code `unreadable_directory`. The files
in it are not known, so it is counted apart, in the warning and in the grade:

```
Health A (93) on 38 of 40 files, 1 directory not read
! 2 of 40 files and 1 directory could not be read: nothing in them was checked
```

An ignored directory, and one Spirolo never enters (`node_modules`), is not named.

## When module resolution cannot load

A checkout before its install often has a `tsconfig.json` whose `extends` names a package
that is not in `node_modules` yet (`astro/tsconfigs/strict`). Spirolo then reads the project
without that base:

- a relative import (`./Banner`) resolves by its path;
- the config's own `baseUrl` and `paths`, and those of any base that is there, still apply;
- an import that still resolves to nothing, such as `@/Banner` when the base holds the alias,
  is left `unknown`. A package that a `package.json` above the file declares is not: it stays
  `unknown_package`, as in any checkout before its install. So does a module that a runner, a
  runtime or a bundler supplies (`@jest/globals`, `bun:test`, `astro:content`).

A `tsconfig.json` that cannot be parsed is not read at all, so only the first point applies.
The rules that read imports would report the holes as findings, so every `check` format says so:

- when the root config failed or the dependencies are not installed, the human report prints
  a `! module resolution failed` warning under the health line, with the config that failed,
  the likely cause and the fix. The fix is to install dependencies (e.g. `npm ci`) only when a
  package that a config extends is missing. A config at fault itself is named with what is
  wrong: `syntax error in tsconfig.json at line 4`, an invalid key or value, a file it extends
  or references that does not exist, a circular `extends`;
- when only nested configs failed in an installed project (a stale `archive/` app extending a
  removed preset), it prints one closing ` note` line instead, naming the directories, the
  imports left unresolved and the rows marked;
- JSON carries a `module_resolution_failed` diagnostic beside the `tsconfig_unloadable` ones:
  `warning` in the first case, `info` in the second;
- a row of orphan-test, untested-hotspot, unused-mock or absence-anchor under a config that
  failed (the whole project when it is the root `tsconfig.json`) gets, when its verdict
  depends on an import left `unknown`, an `unreliable` evidence entry and ends its message
  with `(unreliable: module resolution failed)`, which SARIF, Markdown, annotations and the
  agent view all show. These are the rules a hole in the import graph turns into rows; the
  others that read imports only miss rows, or resolve a relative import by its path. An
  orphan-test or unused-mock row depends on the imports it names, an absence-anchor row on
  those of its own file, and an untested-hotspot row on those of every test file and of what
  they import. So does an orphan-test row for a file no runner collects, which names no
  import: a collected test that imports the file would run it.

These findings keep their severity and id. Marking them unreliable does not exempt
them from gating: a new, decided finding at `warn` or `error` outside the baseline
still fails the build. Findings at `info` do not fail it, so a successful command
does not establish that module resolution worked. A project whose configs all load
gets no module-resolution warning or marked finding.

The annotation cap and escaping rules are implemented in
[`spirolo-report`](../crates/spirolo-report/src/). Reports describe what Spirolo found;
selecting a format does not run the tests or validate a rule's claim.
