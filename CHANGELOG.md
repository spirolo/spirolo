# Changelog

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
