# Contributing

Spirolo is one Rust binary (see [ADR 0001](docs/adr/0001-single-rust-binary.md) and
[the architecture](docs/architecture.md)). Bugs, false positives and feature requests go
through the [issue forms](.github/ISSUE_TEMPLATE/); security reports go through
[SECURITY.md](SECURITY.md).

For usage questions, see [SUPPORT.md](SUPPORT.md). For a small starting task, look
for open issues labelled `good first issue` in this repository. Participation follows
the [code of conduct](CODE_OF_CONDUCT.md).

Before a large change (a new rule, a new output format, a change to how a rule is measured),
open an issue to propose it first, so the approach is agreed before the code is written.

## The dev loop

You need [rustup](https://rustup.rs), which installs the Rust version pinned in
`rust-toolchain.toml` with rustfmt and clippy the first time you run cargo here, Node 20 or
newer with npm, [`just`](https://github.com/casey/just),
[`cargo-nextest`](https://nexte.st), [`typos`](https://github.com/crate-ci/typos),
[`cargo-machete`](https://github.com/bnjbvr/cargo-machete) and
[`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny). Updating snapshots also needs
[`cargo-insta`](https://insta.rs).

```sh
just --list                                            # every recipe
just ci                                                # what CI runs; run it before pushing
cargo fmt --all                                        # format
just clippy                                            # lint alone
cargo insta test --accept --all-features               # accept changed snapshots
```

`just ci` checks formatting (`cargo fmt --all --check`) and spelling (`typos`, configured in
[`typos.toml`](typos.toml)), runs clippy with warnings as errors, builds the workspace from the
committed lockfile, runs every Rust test with nextest, then the doctests, then every committed
Node suite (the editor views, the npm launcher and release metadata, the workflow checks and
the structure baseline below),
looks for a dependency a crate declares and never uses (`cargo machete --with-metadata`, which
reads sources and manifests and builds nothing), and ends with `cargo deny check` (advisories,
bans, licences and sources, configured in [`deny.toml`](deny.toml)). A dependency
`cargo machete` reports wrongly goes under `[package.metadata.cargo-machete]` in its crate's
`Cargo.toml`, with a comment saying why. The required check on a pull request is this one
command, so any of them failing blocks the merge.

Each pull request also runs [`.github/workflows/platforms.yml`](.github/workflows/platforms.yml),
which is not a required check: the nextest suite and the doctests on macOS and Windows, and
`cargo check` with the oldest Rust the workspace declares (`rust-version` in
[`Cargo.toml`](Cargo.toml), read from that file, so a change to `rust-version` changes the
version that job builds with).

It also runs [`.github/workflows/vscode.yml`](.github/workflows/vscode.yml), which is not a
required check either: it builds the binary and runs the extension's Electron suite in a real
VS Code on Ubuntu. To run the suite locally, see
[the extension's README](editors/vscode/README.md#tests).

The structure baseline ([`scripts/public/structure-baseline.json`](scripts/public/structure-baseline.json))
records, for each workspace crate, numbers that say how far it is from
[the architecture](docs/architecture.md): filesystem call sites, files that use oxc, external
normal dependencies, public items against items restricted to the crate, rule-name string
literals outside `spirolo-rules`, public `String` path fields, `thread_local!` uses, and the
lines of `crates/spirolo/src/main.rs`. They are counted on production code only (`src/`,
without `#[cfg(test)]` items and modules); the comments of
[`scripts/public/structure.mjs`](scripts/public/structure.mjs) define each count.
`node scripts/public/structure.mjs` prints them and lists each public `String` path field.
A Node suite in `just ci` fails when a number differs from the baseline. When one rose, the
message names the crate, the number and the sites in each file whose count rose: remove the
new sites, or, when the rise is intended, run `node scripts/public/structure.mjs write` and
say why in the pull request. When one fell, run the same command in the same pull request,
so the gain is kept.

Output is pinned with [insta](https://insta.rs) snapshots (`snapshots/*.snap` next to the
tests). `cargo insta test --accept` accepts every changed snapshot, so read each snapshot diff in `git diff`
before committing it: a snapshot that changed for a reason you cannot name is a bug, not an
update.

A refactor commit changes no snapshot and no assertion, and its pull request shows
`just identity <base>` passing, where `<base>` is the branch it merges into (for example
`just identity origin/main`). The recipe builds the binary at `<base>` in a temporary worktree,
into its own target directory under the system's temporary directory, and builds the working
tree; then it runs both with `check --all --format json` and `--format sarif` on every
directory directly under `crates/*/tests/fixtures/`, and fails on the first run whose stdout or
exit code differs, naming the fixture and format and printing the diff. Spirolo sorts what it
prints and never prints the absolute root, so two builds that behave the same print the same
bytes. It is not part of `just ci`.

Test inputs (the files in a `fixtures/` folder and the strings inside tests) follow three rules:

- An input may be written by hand for the test when it holds no output of another tool (a small
  project that the test runs Spirolo on), or when it was compared with what the real tool writes
  for the same case, in a run of that tool or in its published schema or documentation. The pull
  request names that tool and its version.
- Output captured from another project is committed only when that project's licence allows it
  and the output holds nothing private.
- Never shape an input to make the code pass. An input that the real tool would not write is a
  bug in the test, unless the test is about such input (a damaged or truncated report) and a
  comment in the test says so.

The weekly mutation run ([`.github/workflows/mutants.yml`](.github/workflows/mutants.yml))
mutates every crate and counts the mutants the tests catch. In the gated scope (`GATED` in
[`scripts/public/mutants.mjs`](scripts/public/mutants.mjs): all of `spirolo-inputs`,
`crates/spirolo/src/inputs.rs`, `crates/spirolo/src/ledger.rs`, `crates/spirolo/src/lib.rs`,
`crates/spirolo/src/mcp.rs`, `crates/spirolo-frameworks/src/playwright.rs`,
`crates/spirolo-frameworks/src/vitest.rs`, `crates/spirolo-model/src/config_reader.rs`,
`crates/spirolo-model/src/flake.rs`, `crates/spirolo-report/src/findings.rs`,
`crates/spirolo-report/src/impact.rs` and `crates/spirolo-report/src/sidebar.rs`), a mutant that survives (missed or timed out) fails
the run unless its crate's list in
[`mutants/accepted/`](mutants/accepted) accepts it. Kill a survivor with a test where one can;
to accept one, add a line to its crate's list: the file and the description cargo-mutants
prints, without the line and column, then ` # ` and the reason, for example

```text
crates/spirolo-inputs/src/churn.rs: replace + with * in new_path # equivalent: moves the { into the old side, which is discarded
```

Every line needs a reason: a line without one fails the run. A listed survivor that no longer
survives is reported as stale in the run's summary; remove its line. To measure one crate on a
branch, run `gh workflow run mutants.yml --ref <branch> -f crate=<crate>`.

Each pull request also runs `cargo mutants --in-diff` on the lines it changes
([`.github/workflows/mutants-diff.yml`](.github/workflows/mutants-diff.yml)). It is not a
required check. There a survivor in any crate, gated or not, fails the job unless its crate's
list accepts it; a pull request that changes no mutable Rust line passes and says so.

## Commits

One concern per commit. Subjects follow [Conventional Commits](https://www.conventionalcommits.org)
with an optional issue scope, for example `fix(#542): …`, `feat(website): …`,
`docs(#550): …`. The body says why, and what was measured: counts, timings, the command that
showed the change. Pull requests are merged with merge commits.

## How a rule earns trust

A rule is not trusted because it exists. Each one is measured on an open-source corpus: its
findings are sampled and each is decided true or false by a checker that executes the claim
where it can, and the counts land in [`corpus/rule-status.json`](corpus/rule-status.json), which
the binary embeds. A rule is shown by default (the advisory tier) only above a precision floor,
and it is proven only when it clears a pre-registered bar (a Wilson 95% lower bound of at least
0.9 on the pooled sample, plus a fresh held-out check). Changing a rule means rerunning its
measurement: the method is in [docs/rule-visits/README.md](docs/rule-visits/README.md), the
tiers in [docs/tiers.md](docs/tiers.md), and each rule's record in `docs/rules/<rule>.md`.

## Triage

Every new issue gets a first answer within 7 days: a label from
[`.github/labels.yml`](.github/labels.yml), plus a reply or a request for a reproduction. Fixes
have no deadline. An issue waiting on its reporter for 30 days is closed with a note.

`false-positive` reports come first, because the advisory model depends on them: a rule is
shown by default only while its measured precision clears the floor in
[docs/tiers.md](docs/tiers.md). Such a report also gets its rule label, for example
`rule:weak-assertion`.

## Licence

Contributions are accepted under the [Apache 2.0 licence](LICENSE). Dependency versions are
recorded in [Cargo.lock](Cargo.lock). Third-party dependencies retain their own
licences. Each crate declares its licence or licence-file path in its package
manifest; see the [Cargo manifest reference](https://doc.rust-lang.org/cargo/reference/manifest.html#the-license-and-license-file-fields).
If a pull request changes `Cargo.lock`, say so in its description: a maintainer brings
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) up to date with
`node scripts/public/notices.mjs write` before the next release.
