# Changelog

## 0.1.0-alpha.5 (2026-12-29, advisory alpha)

Fewer wrong findings, and a run that says what it could not read. Two rules no longer
claim that a safeguard is missing when it may be set in a Jest preset Spirolo did not
read. Relative imports resolve without an install, a damaged report costs one record
and not the whole file, and several inputs that ended the run no longer do. No rule is
proven yet.

### Fixes to rules

- `fail-closed-setup`: a Jest config whose `preset` was not read whole gets one *could not
  decide* row that names the preset. It used to get one finding per safeguard, as if the
  preset were empty. A preset installed under the project's `node_modules` is now followed
  when it can be read whole, and `require.resolve('./setup.js')` in a preset's setup list is
  read as that file (#40, fixed in #211).
- `fail-closed-setup`: a safeguard written after the last spread of a Jest or Vitest config
  counts, because nothing in the spread can replace it. What is not found after it stays
  undecided (#43, fixed in #218).
- `gate-truth`: missing coverage thresholds are undecided when the config names a Jest
  preset that was not read, and the thresholds a preset does set count for the configs that
  name it (#220 and #227, fixed in #222 and #231).
- `absence-anchor`: a test that uses an element in a way that throws when it is missing, such
  as `fireEvent.click(element)` or `element.focus()`, is no longer reported (#219, fixed in
  #225).
- `dead-skip`: a word such as `UTF-8`, `ISO-8601` or `TS-2345` in a comment is no longer read
  as a ticket, so the skip beside it is reported (#109, fixed in #180).
- `redundant-test`: a mutation report that names test ids it does not define no longer ends
  the run. A warning names those ids (#202, fixed in #209).
- `orphan-test`: an undecided row names the cause that applies. It used to say that no file is
  at a path where there is one, when a `package.json` could not be read (#228, fixed in #232).

### What a run reads, and what it says about the rest

- A relative import resolves even when the `tsconfig.json` above it cannot be loaded, for
  example before dependencies are installed. The file's own `baseUrl` and `paths` are used, and
  the warning stays. A row is marked unreliable only when its verdict depends on an import that
  stayed unresolved (#47, fixed in #217). A `package.json` that is not valid JSON no longer
  stops the relative imports below it either (#228).
- The health line says how many files the grade covers when some could not be read, and prints
  no grade when no test file was read. The markdown report names the unread files (#44, #210).
- A configuration or data file that cannot be read, a path that is not UTF-8 and a directory
  that cannot be opened are named among the files that were not read (#44, #224).
- `spirolo impact` names the files it could not read, and no longer says that no test file
  reaches a change when some were not read (#229, fixed in #233).
- A source file above 10 MiB, or nested deeper than 1,000 brackets, is skipped and named. A
  deeply nested file no longer ends the run, with or without a snapshot beside it (#101, #103,
  #203).
- One malformed record in a mutation report or a Vitest JSON report costs that record and a
  warning, not the whole report. A bad duration or timestamp is a warning, never a silent zero
  (#70, #71, #72, #73, #133).
- In a JUnit report, a `beforeAll` that throws marks the tests it stopped as failed (#74).
- The churn reader reads paths that git quotes, and the `full` and `fuller` log formats (#75,
  #76).
- Entries of `.spirolorc.jsonc` that Spirolo ignores are named (#67).
- Control characters from the analysed project print as visible escapes in every view (#68).

### New

- `spirolo check --format json --findings-only` prints the findings, diagnostics and gates
  without the model tables, which are most of the file on a large repository (#49, #212).
- The MCP `check` tool takes `findings_only`, with the same meaning (#221, #226).
- Every file attached to a release carries a build provenance attestation. `SECURITY.md` says
  how to check it (#86).

### Servers and editor

- The MCP and editor servers survive a line that is not valid UTF-8 and a request that fails:
  that request gets an error, and the session goes on (#69, #102).
- The VS Code extension ships `semver` 7.8.6, which fixes a slow regular expression (#206). Its
  test suite now runs on every pull request (#171).

### Measurements

The table embedded in the binary is the one from 0.1.0-alpha.2. It is unchanged.

`spirolo check --all` was run with 0.1.0-alpha.4 and with this release on the 59 projects of
the measurement set. 37 projects give the same output and 22 differ. No finding is new and no
exit code changed. 425 findings are gone:

- 274 from `fail-closed-setup`, replaced by 137 undecided rows;
- 148 from `gate-truth`, each now an undecided row;
- 2 from `untested-hotspot` and 1 from `absence-anchor`.

33 undecided `orphan-test` rows and 7 undecided `unused-mock` rows are gone too, because the
imports behind them now resolve.

The rules this release changes were run again on fresh samples of the public projects, at
`1a33364`:

| Rule | Sampled | Right | Wrong | Undecided |
| --- | --- | --- | --- | --- |
| `fail-closed-setup` | 60 | 54 | 0 | 6 |
| `dead-skip` | 41 | 39 | 0 | 2 |
| `absence-anchor` | 39 | 30 | 0 | 9 |
| `gate-truth` | 57 | 42 | 14 | 1 |

The 14 wrong `gate-truth` rows are an open weakness of the rule, not an effect of this release:
the round before it had 14 wrong of 60. Most of them name a config that no CI step runs.

These samples check that the changes broke nothing. They do not replace the rows of the table,
and no rule changes status.

A config that names a `ts-jest` preset is now undecided, because that preset is code Spirolo
does not run. The presets we read set neither safeguard, so some of the findings this release
withholds were probably right.

### Other changes

- The JSON model gains `gates[].preset_unread`, the reasons a Jest preset was not followed. It
  is written only when there is one.
- `serde_json` 1.0.157 fixes RUSTSEC-2026-0649 and RUSTSEC-2026-0650. With the second, a crafted
  JSON file could end the run (#159).
- The table of `THIRD_PARTY_NOTICES.md` is generated from the lock file again (#208).

### Upgrade

```sh
npm install -D spirolo@alpha
```

## 0.1.0-alpha.4 (2026-12-07, advisory alpha)

A fix release. Two reported false positives are gone, one in `dead-skip` and one in
`fail-closed-setup`, and a run that could not read some files now says so. No rule is
proven yet.

### Fixes

- `dead-skip`: an issue link written between the opening parenthesis of a skip and its
  title, where a formatter puts it when it breaks a long call, now counts. A `describe`
  is read the same way (#57, fixed in #110).
- `fail-closed-setup`: a Jest setup file written `<rootDir>/jest.setup.js` is now read.
  `<rootDir>` is the `rootDir` the config sets or, without one, the directory of the
  config. The safeguards that file provides are no longer reported as missing (#41, fixed
  in #112).
- `fail-closed-setup`: a config that lists a setup file by a relative or `<rootDir>` path
  that Spirolo does not read now gets one *could not decide* row that names the file. It
  used to get one finding per safeguard, as if the file were empty. A path written
  without its extension (`./jest.setup`) and a file outside the analysed directory are
  such files (#41, fixed in #112).
- `fail-closed-setup`: a setup path through `node_modules` that is not installed
  (`<rootDir>/node_modules/regenerator-runtime/runtime`) is passed over as a package name
  is, and the config is judged on its other setup files. It is read when it is installed
  (#41, fixed in #127).
- `fail-closed-setup`: in a shared Jest config that a package config `require`s,
  `rootDir: __dirname` is the directory of the shared file, where Node evaluates it, not
  the package's. Its `<rootDir>` setup files are read from there. When that directory is
  outside the analysed one, those files get one *could not decide* row and the rest of
  the config is judged as usual (#41, fixed in #130).
- `spirolo check` and the family commands print a warning under the health line when
  files could not be read: how many, the first three with the reason, and a count of the
  rest. `spirolo check --agent` prints one `diagnostic` row per such file. Before, a
  project Spirolo could not read looked like a clean one (#44, first part in #113). The
  score, the exit code and the markdown, SARIF and annotation formats do not change yet.
  File names and messages in these lines print control characters, Unicode line
  separators and bidirectional controls as visible `\u{..}` escapes, so a file name
  cannot drive the terminal or split a row (#126).

### Measurements

The table embedded in the binary is the one from 0.1.0-alpha.2. It is unchanged.

The two rules this release changes were run again on the public projects of the
measurement set, as a check that the fixes broke nothing: `fail-closed-setup` with the
code of this release (main at `01e2a19`), `dead-skip` with main at `cc80877`, whose
`dead-skip` code is the same. No sampled finding was judged wrong:

| Rule | Sampled | Right | Wrong | Undecided |
| --- | --- | --- | --- | --- |
| `dead-skip` | 41 | 39 | 0 | 2 |
| `fail-closed-setup` | 60 | 51 | 0 | 9 |

These are fresh samples checked by the same checkers as before. They do not replace the
rows of the table, and no rule changes status.

### Other changes

- The JSON model gains `gates[].setup.unopened`, the setup files a config lists that were
  not read. It is written only when it is not empty.
- `pin-project-lite` 0.2.17 was withdrawn from crates.io; the lock file moves to 0.2.19
  (#108).

### Upgrade

```sh
npm install -D spirolo@alpha
```

## 0.1.0-alpha.3 (2026-11-26, advisory alpha)

A fix release. Four reported false positives are gone, three in `absence-anchor` and one
in `dead-skip`, and a crash on an unusual file name is fixed. No rule is proven yet.

### Fixes

- `absence-anchor`: `toBeEmptyDOMElement()` on an element read off the render now counts
  as an anchor, so the test is no longer reported (#51, fixed in #54).
- `absence-anchor`: an element read through a helper's result or by index counts as an
  anchor, for example `const { row } = renderGrid()`, `renderGrid().row` or `items[0]`
  from a `querySelectorAll`. `container`, `baseElement`, an index into a list query for
  `body`, `html` or `head`, and an Angular fixture's `nativeElement` survive an empty
  render, so they are still read as absence (#52, fixed in #55).
- `absence-anchor`: an anchoring assertion written in a helper the test calls now counts
  (#53, fixed in #56).
- `dead-skip`: an issue link written on a `describe` covers the skips written directly in
  it (#48, fixed in #50, contributed by bfs2021).
- A churn log path whose `}` comes before its `{`, such as `src/a}b{c.ts`, no longer stops
  the run with a panic. It is read as a plain path (#29).

### Measurements

The table embedded in the binary is the one from 0.1.0-alpha.2. The fixes only remove
findings the rules reported wrongly; they were not measured again for this release.

### Other changes

- Every crate states the real minimum Rust version, 1.98, for builds from source (#36).
- Dependency updates, including the oxc parser group (#19, #21, #38).

### Upgrade

```sh
npm install -D spirolo@alpha
```

## 0.1.0-alpha.2 (2026-11-20, advisory alpha)

A measurement release. The analyzer's rules are unchanged; the table embedded in the
binary, which labels every finding, carries newer and larger samples for two default
rules. No rule is proven yet.

### Measurements

Both rules were measured again with the 0.1.0-alpha.1 binary on the public projects of
the measurement set. The other rows are unchanged.

| Rule | Before | Now |
| --- | --- | --- |
| `absence-anchor` | 16 right of 20 decided | 28 right of 28 decided |
| `dead-skip` | 18 right of 18 decided | 39 right of 39 decided |

For `absence-anchor`, the rule is the same and the figure is a fresh sample of 39
findings, checked by a checker that now decides test shapes it used to leave undecided (a
title written with `it.each`, a file that names its test environment in a comment, a suite
that silences the console). The sample differs from the previous one, so the change cannot
be credited to the checker alone: of the 17 findings present in both, 3 that were undecided
are now decided and no verdict changed. The earlier figure, 16 of 20, comes from a sample
taken before the release of 0.1.0-alpha.1; the three most recent samples have had no
finding judged wrong. Of the 39 sampled findings, 11 are still undecided: the render sits in an
imported helper the checker cannot reach, the project's tests do not run in the
measurement environment, or the test does not render with React.

For `dead-skip`, the checker reads the skip the same way the rule does, so it is a weaker
check than one that runs code. Treat its figure as agreement with a written definition.

### Held-out check of `fail-closed-setup`

A rule becomes proven only after a check on projects that were never used to tune it,
with at least 20 findings decided and at most 2 wrong. That check was run for
`fail-closed-setup`, in two parts: 54 findings were sampled on 24 projects, 18 were
decided, all 18 right, none wrong. 36 could not be decided, 31 of them because the
project's tests do not run in the measurement environment. Eighteen is short of twenty,
so the rule is not proven and stays advisory. Its row in the table is unchanged.

### Upgrade

```sh
npm install -D spirolo@alpha
```

`spirolo rule-status` prints the new table. The findings shown and the exit codes do not
change, only the measured figures printed beside them.

## 0.1.0-alpha.1 (2026-11-08, advisory alpha)

The first public release. Spirolo analyzes JavaScript and TypeScript test suites
without running them. No rule is proven yet, and findings do not fail a command
unless you opt a supported rule into gating.

```sh
npm install -D spirolo@alpha
npx spirolo check
```

### What ships

- A native CLI that reads tests, source code and runner configuration together.
  Reports are available as terminal text, JSON, SARIF, Markdown and GitHub
  annotations. Findings carry the rule's measured status.
- `spirolo explain <rule>` describes the rule and its evidence. `spirolo rule-status`
  prints the measurement table embedded in the binary.
- An LSP server and `spirolo mcp` for tools that use the Model Context Protocol.
- The npm launcher `spirolo` and native packages `spirolo-<platform>` for Linux
  with glibc and macOS, on x64 and arm64. The launcher selects the native package
  without a postinstall download. The packages are published with npm provenance,
  under the `alpha` tag: plain `npm install spirolo` does not install the alpha.
- The same binaries as archives on the GitHub release, with `SHA256SUMS`.

Windows and Alpine/musl are not release targets. The VS Code extension is built
from this repository but not yet published to the Marketplace.

### Default rules

The default report shows advisory findings from these rules:

| Rule | What to inspect |
| --- | --- |
| `absence-anchor` | An assertion checks that something is absent without checking that expected content rendered. |
| `dead-skip` | A skipped test lacks a linked issue, or a focused test prevents other tests from running. |
| `duplicate-test` | Test bodies and their modeled setup look equivalent. Review their purpose before removing either. |
| `fail-closed-setup` | Runner setup lacks guards for mock cleanup, console errors or unhandled requests. |

Advisory rules have at least 15 decided findings and measured precision of at
least 0.80. That evidence does not prove a rule or predict its accuracy on your
project. Findings default to `info`. A `warn` or `error` override in
`.spirolorc.jsonc` makes an advisory or experimental rule visible and lets its
findings fail the command, subject to the rule's allowed severities.

### Experimental and hidden rules

`flake-candidate`, `gate-truth`, `untested-hotspot` and `unused-mock` are
experimental. Their evidence is too limited or their measured precision is below
the advisory threshold. Their findings appear with `spirolo check --all`, or when
an allowed severity override opts them in.

`flake-observed` has status `FAIL`: it can combine reports from different runner
configurations and mistake a load failure in one for a flaky test in another.
`data-layer-mock`, `generator-walk`, `handler-drift`, `orphan-test`,
`redundant-test`, `stale-snapshot` and `weak-assertion` have status `DROPPED`.
These rules are hidden by default. `--all` reveals their findings, but they
remain informational and never gate, even with a severity override.

The same default filtering applies across report formats, family commands, MCP
and LSP. `--all` changes visibility, not severity. See [rule tiers](docs/tiers.md)
for the policy and override examples.

### Other limitations

- The health grade is provisional and includes experimental and hidden findings.
  It is not a count of confirmed bugs.
- Missing dependencies or an unreadable TypeScript configuration can prevent
  module resolution. The report warns about the failure and marks affected
  findings unreliable; that warning does not change the exit code.
- `explain` links to rule write-ups by repository-relative path.

## 0.1.0-rc.1 (unpublished release candidate)

- Staged Linux and macOS native packages with an npm launcher that uses optional
  platform dependencies and no postinstall download.
- Packaged the VS Code extension as a VSIX, preferring the workspace's npm binary
  before falling back to `spirolo.path` or PATH.
- Added `spirolo mcp`, Markdown summaries and capped GitHub annotations.
- Embedded rule measurements and generated the README status table from them.
- Made unproven rules informational by default, with explicit severity overrides
  for projects that choose to gate on their findings.

This candidate was rehearsed locally and never published.
