// The weekly mutation run (.github/workflows/mutants.yml) and the run on the lines a pull
// request changes (.github/workflows/mutants-diff.yml).
//
//   CRATE=<crate or empty> node scripts/public/mutants.mjs plan
//   node scripts/public/mutants.mjs run <title> -- cargo mutants ...
//   CRATE=<crate or empty> node scripts/public/mutants.mjs totals <directory>
//   node scripts/public/mutants.mjs survivors <directory>
//
// `plan` prints the job matrix as a `matrix=` line for $GITHUB_OUTPUT: one row per shard.
// `run` executes cargo-mutants, appends the counts it left in mutants.out/outcomes.json to
// the job summary, and exits 0 whenever mutants were tested, survivors or not: a shard
// measures, and `totals` judges the survivors. A run that tested nothing is the failure.
// `totals` sums the shards' outcomes.json files, one directory per downloaded artifact, into
// one job-summary row per crate. It fails when a shard did not finish, and when a survivor
// (missed.txt or timeout.txt) in the gated scope is not on its crate's list in
// mutants/accepted; a listed survivor that no longer appears is reported as stale.
// `survivors` judges the one mutants.out of an in-diff run: every survivor, in any crate,
// fails unless its crate's list accepts it.
import { spawnSync } from 'node:child_process';
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

// Shards per mutated crate, about 120 mutants each. Measured on the first full run
// (2026-11-21, 44 shards, 2,538 runner minutes): a mutant costs 9 to 25 seconds in five
// crates and 42 in spirolo-model (rebuild and relink the workspace's tests, then run them),
// so a shard took 14 to 97 minutes, well inside the six hours a job may take. Each shard
// spends 67 to 104 seconds outside the mutation step (setup, the baseline, the upload), 61
// minutes or 2.4% of the run in all, so fewer, larger shards would save almost nothing; what keeps the run out of the way of other jobs
// is `max-parallel` in the workflow, not this table. Recount with
// `cargo mutants --list --package <crate> | wc -l` (2026-11: 323, 558, 223, 2215, 569, 1201).
// The binary was recounted on 2026-12-15, when its command bodies (src/lib.rs) stopped being
// excluded from mutation: 440 mutants, so 4 shards.
const SHARDS = {
  spirolo: 4,
  'spirolo-frameworks': 5,
  'spirolo-inputs': 2,
  'spirolo-model': 19,
  'spirolo-report': 5,
  'spirolo-rules': 10,
};

// Where a survivor fails the run unless its crate's list in mutants/accepted accepts it: a
// crate's directory (ending in `/`) or one file. Elsewhere a survivor is only counted.
const GATED = {
  spirolo: [
    'crates/spirolo/src/inputs.rs',
    'crates/spirolo/src/ledger.rs',
    'crates/spirolo/src/lib.rs',
    'crates/spirolo/src/mcp.rs',
  ],
  'spirolo-frameworks': [
    'crates/spirolo-frameworks/src/playwright.rs',
    'crates/spirolo-frameworks/src/vitest.rs',
  ],
  'spirolo-inputs': ['crates/spirolo-inputs/'],
  'spirolo-model': [
    'crates/spirolo-model/src/config_reader.rs',
    'crates/spirolo-model/src/flake.rs',
  ],
  'spirolo-report': [
    'crates/spirolo-report/src/findings.rs',
    'crates/spirolo-report/src/impact.rs',
    'crates/spirolo-report/src/sidebar.rs',
  ],
};

export function shardPlan(only = '') {
  if (only && !Object.hasOwn(SHARDS, only)) {
    throw new Error(`${only} is not a mutated crate (${Object.keys(SHARDS).join(', ')})`);
  }
  return Object.entries(SHARDS).filter(([crate]) => !only || crate === only)
    .flatMap(([crate, shards]) => Array.from({ length: shards }, (_, shard) => ({ crate, shard, shards })));
}

// cargo-mutants 27.1.0 exit statuses (https://mutants.rs/exit-codes.html, src/exit_code.rs).
// Under 0, 2 and 3 the mutants were tested; under every other status they were not.
const MEASURED = new Map([
  [0, 'every viable mutant was caught'],
  [2, 'some mutants were missed'],
  [3, 'some mutants timed out'],
]);
const NOT_MEASURED = new Map([
  [1, 'bad arguments or another error'],
  [4, 'the tests fail or hang before any mutation'],
  [5, 'the --in-diff diff does not match the tree'],
  [6, 'the --in-diff diff is not valid'],
  [70, 'internal error'],
]);

// Runs the command: its counts when it measured, or why it measured nothing.
function outcome(command) {
  const { status, signal, error } = spawnSync(command[0], command.slice(1), { stdio: 'inherit' });
  if (error) return { failure: `${command[0]} did not run: ${error.message}.` };
  if (signal) return { failure: `cargo-mutants was killed by ${signal}.` };
  if (!MEASURED.has(status)) {
    return { failure: `cargo-mutants exited ${status}: ${NOT_MEASURED.get(status) ?? 'unknown exit status'}.` };
  }
  // Given --in-diff, cargo-mutants 27.1.0 exits 0 before writing mutants.out when the diff is
  // empty, changes no Rust file, or changes no Rust line it can mutate (src/in_diff.rs).
  const inDiff = command.some((argument) => argument === '--in-diff' || argument.startsWith('--in-diff='));
  if (inDiff && status === 0 && !existsSync('mutants.out')) return { unchanged: true };
  let counts;
  try {
    counts = JSON.parse(readFileSync('mutants.out/outcomes.json', 'utf8'));
  } catch {
    return { failure: `cargo-mutants exited ${status} and left no readable mutants.out/outcomes.json.` };
  }
  const empty = unmeasured(counts);
  if (empty) return { failure: `cargo-mutants exited ${status} and ${empty}.` };
  return { status, counts };
}

// Why counts that cargo-mutants wrote are still not a measurement.
function unmeasured(counts) {
  if (!(counts.total_mutants > 0)) return 'tested no mutant';
  // Every build failed (a full disk, say), so no mutant reached the tests.
  if (counts.unviable === counts.total_mutants) return 'every mutant was unviable';
  return undefined;
}

function run(title, command) {
  const { failure, unchanged, status, counts } = outcome(command);
  const lines = failure ? [`Not measured. ${failure}`]
    : unchanged ? ['No mutable Rust line: the diff changes no line cargo-mutants can mutate.'] : [
    '| Tested | Caught | Missed | Unviable | Timeout |',
    '| ---: | ---: | ---: | ---: | ---: |',
    `| ${counts.total_mutants} | ${counts.caught} | ${counts.missed} | ${counts.unviable} | ${counts.timeout} |`,
    '',
    `cargo-mutants exited ${status}: ${MEASURED.get(status)}.`,
  ];
  report(`### Mutants: ${title}\n\n${lines.join('\n')}\n`, failure && lines[0]);
}

const COUNTS = ['total_mutants', 'caught', 'missed', 'unviable', 'timeout'];

function totals(directory, only) {
  const rows = [];
  // Every list is read, gated or not: the run on a pull request's lines accepts from each.
  const { accepted, unreadable } = acceptedLists([...new Set(shardPlan(only).map(({ crate }) => crate))]
    .filter((crate) => existsSync(`mutants/accepted/${crate}.txt`)));
  const unaccepted = [];
  const survived = new Set();
  for (const { crate, shard, shards } of shardPlan(only)) {
    let row = rows.find((candidate) => candidate.crate === crate);
    if (!row) rows.push(row = { crate, reported: 0, shards, counts: COUNTS.map(() => 0) });
    const shardDirectory = `${directory}/mutants-${crate}-${shard}-of-${shards}`;
    let counts;
    try {
      counts = JSON.parse(readFileSync(`${shardDirectory}/outcomes.json`, 'utf8'));
    } catch {
      continue;
    }
    // Without an end time the shard was stopped part-way, and its counts are partial.
    if (!counts.end_time || unmeasured(counts)) continue;
    row.reported += 1;
    row.counts = row.counts.map((sum, index) => sum + counts[COUNTS[index]]);
    for (const kind of ['missed', 'timeout']) {
      for (const line of readFileSync(`${shardDirectory}/${kind}.txt`, 'utf8').split('\n').filter(Boolean)) {
        if (accepted.get(crate)?.has(key(line))) survived.add(`${crate} ${key(line)}`);
        else if (gated(crate, line)) unaccepted.push(`- ${crate}: \`${line}\` (${kind})`);
      }
    }
  }
  const sum = (pick) => rows.reduce((total, row) => total + pick(row), 0);
  rows.push({
    crate: '**Total**', reported: sum((row) => row.reported), shards: sum((row) => row.shards),
    counts: COUNTS.map((_, index) => sum((row) => row.counts[index])),
  });
  const shards = (row) => `${row.reported}/${row.shards}${row.reported < row.shards ? ' (incomplete)' : ''}`;
  const lines = [
    '| Crate | Shards | Tested | Caught | Missed | Unviable | Timeout |',
    '| :--- | ---: | ---: | ---: | ---: | ---: | ---: |',
    ...rows.map((row) => `| ${row.crate} | ${shards(row)} | ${row.counts.join(' | ')} |`),
  ];
  const { reported, shards: planned } = rows.at(-1);
  const failures = [];
  if (reported < planned) {
    failures.push(`Incomplete: ${planned - reported} of ${planned} shards did not finish measuring, and their mutants are not counted.`);
  }
  if (unaccepted.length) {
    failures.push(unaccepted.length === 1
      ? "Not accepted: 1 survivor in the gated scope is not on its crate's list in mutants/accepted."
      : `Not accepted: ${unaccepted.length} survivors in the gated scope are not on their crate's list in mutants/accepted.`,
    unaccepted.join('\n'));
  }
  if (unreadable.length) {
    failures.push(UNREADABLE, unreadable.join('\n'));
  }
  const failure = failures.join('\n\n');
  if (failure) lines.push('', failure);
  // Only a crate whose every shard reported can say that a listed survivor is gone.
  const stale = rows.filter((row) => accepted.has(row.crate) && row.reported === row.shards)
    .flatMap(({ crate }) => [...accepted.get(crate)].filter((listed) => !survived.has(`${crate} ${listed}`))
      .map((listed) => `- ${crate}: \`${listed}\``));
  if (stale.length) {
    lines.push('', stale.length === 1
      ? 'Stale: 1 accepted survivor was caught or is gone; its line can be removed from mutants/accepted.'
      : `Stale: ${stale.length} accepted survivors were caught or are gone; their lines can be removed from mutants/accepted.`,
    '', ...stale);
  }
  report(`### Mutants per crate\n\n${lines.join('\n')}\n`, failure);
}

// The survivors of one in-diff run (its mutants.out directory), in every crate: a diff is
// small enough to read, so each survivor fails the job unless its crate's list accepts it.
function survivors(directory) {
  // The run step passes without mutants.out only when the diff changes no mutable Rust line.
  if (!existsSync(directory)) return report('### Survivors\n\nNo survivor: no mutant was tested.\n');
  const found = ['missed', 'timeout'].flatMap((kind) => readFileSync(`${directory}/${kind}.txt`, 'utf8')
    .split('\n').filter(Boolean).map((line) => ({ kind, line, crate: line.match(/^crates\/([^/]+)\//)?.[1] })));
  const { accepted, unreadable } = acceptedLists([...new Set(found.map(({ crate }) => crate))]
    .filter((crate) => existsSync(`mutants/accepted/${crate}.txt`)));
  const unaccepted = found.filter(({ crate, line }) => !accepted.get(crate)?.has(key(line)))
    .map(({ kind, line, crate }) => `- ${crate}: \`${line}\` (${kind})`);
  const failures = [];
  if (unaccepted.length) {
    failures.push(unaccepted.length === 1
      ? "Not accepted: 1 survivor is not on its crate's list in mutants/accepted."
      : `Not accepted: ${unaccepted.length} survivors are not on their crate's list in mutants/accepted.`,
    unaccepted.join('\n'));
  }
  if (unreadable.length) failures.push(UNREADABLE, unreadable.join('\n'));
  const failure = failures.join('\n\n');
  const accepting = !found.length ? 'No survivor.' : found.length === 1 ? "1 survivor, on its crate's list in mutants/accepted."
    : `${found.length} survivors, each on its crate's list in mutants/accepted.`;
  report(`### Survivors\n\n${failure || accepting}\n`, failure);
}

// A survivor as missed.txt or timeout.txt names it (file:line:column: description), without
// the line and column, so that an edit above the mutant leaves its key as it was.
function key(survivor) {
  return survivor.replace(/^(.*?):\d+:\d+: /, '$1: ');
}

const UNREADABLE = 'Unreadable list: each line of mutants/accepted is `<file>: <description> # <reason>`.';

// The keys each crate's list accepts: one line each, `<file>: <description> # <reason>`;
// a blank line or one starting with `#` is a comment. A line without a reason is unreadable,
// and still names its key, so that its survivor is not reported a second time.
function acceptedLists(crates) {
  const unreadable = [];
  const accepted = new Map(crates.map((crate) => {
    const keys = new Set();
    readFileSync(`mutants/accepted/${crate}.txt`, 'utf8').split('\n').forEach((line, index) => {
      if (!line.trim() || line.startsWith('#')) return;
      const [listed, reason] = splitOnce(line, ' # ');
      if (!reason?.trim()) unreadable.push(`- mutants/accepted/${crate}.txt line ${index + 1} gives no reason: \`${line}\``);
      keys.add(listed);
    });
    return [crate, keys];
  }));
  return { accepted, unreadable };
}

function splitOnce(text, separator) {
  const at = text.indexOf(separator);
  return at < 0 ? [text] : [text.slice(0, at), text.slice(at + separator.length)];
}

// Whether a survivor, as missed.txt or timeout.txt names it, is in its crate's gated scope.
function gated(crate, survivor) {
  const file = survivor.slice(0, survivor.indexOf(':'));
  return (GATED[crate] ?? []).some((scope) => (scope.endsWith('/') ? file.startsWith(scope) : file === scope));
}

// To the job summary on GitHub, with a failure repeated in the log; to stdout elsewhere.
function report(summary, failure) {
  if (process.env.GITHUB_STEP_SUMMARY) {
    appendFileSync(process.env.GITHUB_STEP_SUMMARY, summary);
    if (failure) console.error(failure);
  } else process.stdout.write(summary);
  if (failure) process.exitCode = 1;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try {
    const [mode, title, separator, ...command] = process.argv.slice(2);
    if (mode === 'plan') console.log(`matrix=${JSON.stringify({ include: shardPlan(process.env.CRATE) })}`);
    else if (mode === 'run' && separator === '--' && command.length) run(title, command);
    else if (mode === 'totals' && title) totals(title, process.env.CRATE);
    else if (mode === 'survivors' && title) survivors(title);
    else throw new Error('usage: node scripts/public/mutants.mjs plan | run <title> -- <command...> | totals <directory> | survivors <directory>');
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
