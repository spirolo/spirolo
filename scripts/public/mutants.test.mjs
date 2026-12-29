import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { shardPlan } from './mutants.mjs';

const script = fileURLToPath(new URL('./mutants.mjs', import.meta.url));

// Runs the wrapper around a stand-in for cargo-mutants: a command that leaves the given
// outcomes.json (as cargo-mutants 27.1.0 writes it) and exits with the given status.
function run({ status, outcomes, command = [process.execPath, '-e', `process.exit(${status})`], summaryFile = true }) {
  const cwd = mkdtempSync(join(tmpdir(), 'spirolo-mutants-'));
  try {
    if (outcomes) {
      mkdirSync(join(cwd, 'mutants.out'));
      writeFileSync(join(cwd, 'mutants.out/outcomes.json'), JSON.stringify(outcomes));
    }
    const summary = join(cwd, 'summary.md');
    writeFileSync(summary, '');
    const result = spawnSync(process.execPath, [script, 'run', 'spirolo-inputs 0/2', '--', ...command], {
      cwd, encoding: 'utf8', env: { ...process.env, GITHUB_STEP_SUMMARY: summaryFile ? summary : '' },
    });
    return { status: result.status, stdout: result.stdout, stderr: result.stderr, summary: readFileSync(summary, 'utf8') };
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
}

const counted = { total_mutants: 223, caught: 10, missed: 206, unviable: 7, timeout: 0, success: 0, outcomes: [] };

test('a run that tested mutants and left survivors is a measurement: the job passes and reports the counts', () => {
  const { status, summary } = run({ status: 2, outcomes: counted });
  assert.equal(status, 0);
  assert.equal(summary, [
    '### Mutants: spirolo-inputs 0/2',
    '',
    '| Tested | Caught | Missed | Unviable | Timeout |',
    '| ---: | ---: | ---: | ---: | ---: |',
    '| 223 | 10 | 206 | 7 | 0 |',
    '',
    'cargo-mutants exited 2: some mutants were missed.',
    '',
  ].join('\n'));
});

test('a run with nothing missed, or with timeouts, is a measurement too', () => {
  const clean = run({ status: 0, outcomes: { ...counted, caught: 216, missed: 0 } });
  assert.equal(clean.status, 0);
  assert.match(clean.summary, /\| 223 \| 216 \| 0 \| 7 \| 0 \|\n\ncargo-mutants exited 0: every viable mutant was caught\.\n$/);
  const slow = run({ status: 3, outcomes: { ...counted, missed: 204, timeout: 2 } });
  assert.equal(slow.status, 0);
  assert.match(slow.summary, /\| 223 \| 10 \| 204 \| 7 \| 2 \|\n\ncargo-mutants exited 3: some mutants timed out\.\n$/);
});

test('a failing baseline measured nothing: the job fails and says so, without counts', () => {
  const { status, stderr, summary } = run({ status: 4, outcomes: { ...counted, total_mutants: 0, caught: 0, missed: 0, unviable: 0 } });
  assert.equal(status, 1);
  const reason = 'Not measured. cargo-mutants exited 4: the tests fail or hang before any mutation.';
  assert.equal(summary, `### Mutants: spirolo-inputs 0/2\n\n${reason}\n`);
  assert.ok(stderr.includes(reason));
});

test('any other exit status is a run that did not measure', () => {
  for (const [code, meaning] of [
    [1, 'bad arguments or another error'], [5, 'the --in-diff diff does not match the tree'], [6, 'the --in-diff diff is not valid'],
    [70, 'internal error'], [101, 'unknown exit status'],
  ]) {
    const { status, summary } = run({ status: code, outcomes: counted });
    assert.equal(status, 1, `exit ${code}`);
    assert.ok(summary.endsWith(`\nNot measured. cargo-mutants exited ${code}: ${meaning}.\n`), summary);
  }
});

test('a passing exit status with no mutant tested is not a measurement', () => {
  const empty = run({ status: 0, outcomes: { ...counted, total_mutants: 0, caught: 0, missed: 0, unviable: 0 } });
  assert.equal(empty.status, 1);
  assert.ok(empty.summary.endsWith('\nNot measured. cargo-mutants exited 0 and tested no mutant.\n'), empty.summary);
  const absent = run({ status: 2 });
  assert.equal(absent.status, 1);
  assert.ok(absent.summary.endsWith('\nNot measured. cargo-mutants exited 2 and left no readable mutants.out/outcomes.json.\n'), absent.summary);
});

test('a run on a diff that changes no mutable Rust line is green, and says so in one line', () => {
  // cargo-mutants 27.1.0 given --in-diff exits 0 and writes no mutants.out when the diff is
  // empty, changes no Rust file, or changes only Rust lines it cannot mutate (a comment).
  const exit = [process.execPath, '-e', 'process.exit(0)', '--'];
  for (const argument of [['--in-diff', 'pr.diff'], ['--in-diff=pr.diff']]) {
    const { status, summary } = run({ command: [...exit, ...argument] });
    assert.equal(status, 0, argument.join(' '));
    assert.equal(summary, '### Mutants: spirolo-inputs 0/2\n\nNo mutable Rust line: the diff changes no line cargo-mutants can mutate.\n');
  }
  // Without --in-diff the same run measured nothing, and fails.
  assert.equal(run({ command: exit }).status, 1);
  // With it, a run that failed before testing still fails.
  assert.equal(run({ command: [process.execPath, '-e', 'process.exit(5)', '--', '--in-diff', 'pr.diff'] }).status, 1);
  // And one that says it missed mutants but left no mutants.out to name them fails too.
  const missed = run({ command: [process.execPath, '-e', 'process.exit(2)', '--', '--in-diff', 'pr.diff'] });
  assert.equal(missed.status, 1);
  assert.ok(missed.summary.endsWith('\nNot measured. cargo-mutants exited 2 and left no readable mutants.out/outcomes.json.\n'), missed.summary);
});

test('a command that cannot start did not measure', () => {
  const { status, stderr, summary } = run({ command: ['no-such-cargo'] });
  assert.equal(status, 1);
  assert.match(summary, /\nNot measured\. no-such-cargo did not run: /);
  assert.match(stderr, /Not measured\. no-such-cargo did not run: /);
});

test('the plan is one matrix row per shard, for every crate or for the one a manual run names', () => {
  const plan = (crate) => spawnSync(process.execPath, [script, 'plan'], { encoding: 'utf8', env: { ...process.env, CRATE: crate } });
  const all = JSON.parse(plan('').stdout.replace(/^matrix=/, '')).include;
  assert.ok(plan('').stdout.startsWith('matrix='), 'a line the plan job appends to $GITHUB_OUTPUT');
  for (const { crate, shards } of all) {
    // All shards of a crate must agree on the denominator, or they would not partition its mutants.
    assert.deepEqual(all.filter(row => row.crate === crate).map(row => [row.shard, row.shards]),
      Array.from({ length: shards }, (_, shard) => [shard, shards]), crate);
  }
  const one = JSON.parse(plan('spirolo-inputs').stdout.replace(/^matrix=/, '')).include;
  assert.deepEqual(one, all.filter(row => row.crate === 'spirolo-inputs'));
  assert.ok(one.length > 0);

  const unknown = plan('spirolo-bench');
  assert.equal(unknown.status, 1);
  assert.match(unknown.stderr, /spirolo-bench is not a mutated crate \(spirolo, /);
});

test('a shard whose every mutant failed to build measured nothing', () => {
  // For example a full disk: each build fails, so no mutant ever reached the tests.
  const { status, summary } = run({ status: 0, outcomes: { ...counted, total_mutants: 7, caught: 0, missed: 0, unviable: 7 } });
  assert.equal(status, 1);
  assert.ok(summary.endsWith('\nNot measured. cargo-mutants exited 0 and every mutant was unviable.\n'), summary);
});

test('outside GitHub the summary goes to stdout and a failure is said once', () => {
  const { status, stdout, stderr } = run({ status: 4, summaryFile: false });
  assert.equal(status, 1);
  assert.equal(`${stdout}${stderr}`.match(/Not measured\./g).length, 1);
});

// Runs `totals` over downloaded shard artifacts: one directory per shard, named like the
// artifact, holding that shard's mutants.out contents. `survivors` gives a shard's missed.txt
// and timeout.txt lines, as cargo-mutants 27.1.0 writes them (file:line:column: description);
// `accepted` gives the lists under mutants/accepted, by crate.
function totals(crate, shards, { survivors = {}, accepted = { spirolo: '', 'spirolo-inputs': '' } } = {}) {
  const cwd = mkdtempSync(join(tmpdir(), 'spirolo-mutants-'));
  try {
    for (const [name, outcomes] of Object.entries(shards)) {
      mkdirSync(join(cwd, 'shards', name), { recursive: true });
      if (!outcomes) continue;
      writeFileSync(join(cwd, 'shards', name, 'outcomes.json'), JSON.stringify(outcomes));
      for (const kind of ['missed', 'timeout']) {
        writeFileSync(join(cwd, 'shards', name, `${kind}.txt`), (survivors[name]?.[kind] ?? []).map(line => `${line}\n`).join(''));
      }
    }
    mkdirSync(join(cwd, 'mutants/accepted'), { recursive: true });
    for (const [listed, text] of Object.entries(accepted)) writeFileSync(join(cwd, `mutants/accepted/${listed}.txt`), text);
    const summary = join(cwd, 'summary.md');
    writeFileSync(summary, '');
    const result = spawnSync(process.execPath, [script, 'totals', 'shards'], {
      cwd, encoding: 'utf8', env: { ...process.env, CRATE: crate, GITHUB_STEP_SUMMARY: summary },
    });
    return { status: result.status, stderr: result.stderr, summary: readFileSync(summary, 'utf8') };
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
}

const finished = { ...counted, end_time: '2026-11-21T22:09:31Z' };

test('the totals are one row per crate, summed over its shards, and a total row', () => {
  const { status, summary } = totals('spirolo-inputs', {
    'mutants-spirolo-inputs-0-of-2': { ...finished, total_mutants: 112, caught: 50, missed: 55, unviable: 5, timeout: 2 },
    'mutants-spirolo-inputs-1-of-2': { ...finished, total_mutants: 111, caught: 10, missed: 99, unviable: 2, timeout: 0 },
  });
  assert.equal(summary, [
    '### Mutants per crate',
    '',
    '| Crate | Shards | Tested | Caught | Missed | Unviable | Timeout |',
    '| :--- | ---: | ---: | ---: | ---: | ---: | ---: |',
    '| spirolo-inputs | 2/2 | 223 | 60 | 154 | 7 | 2 |',
    '| **Total** | 2/2 | 223 | 60 | 154 | 7 | 2 |',
    '',
  ].join('\n'));
  assert.equal(status, 0);
});

test('a crate with a shard that did not finish measuring is shown incomplete, and the totals fail', () => {
  const full = { ...finished, total_mutants: 100, caught: 40, missed: 50, unviable: 10, timeout: 0 };
  const shards = (crate, count) => Object.fromEntries(
    Array.from({ length: count }, (_, shard) => [`mutants-${crate}-${shard}-of-${count}`, full]));
  const { status, stderr, summary } = totals('', {
    ...shards('spirolo', 4), ...shards('spirolo-frameworks', 5), ...shards('spirolo-inputs', 2),
    ...shards('spirolo-model', 19), ...shards('spirolo-report', 5), ...shards('spirolo-rules', 10),
    // Killed by the step timeout: cargo-mutants never wrote an end time, so its counts are partial.
    'mutants-spirolo-model-3-of-19': { ...full, end_time: null },
    // Every build failed.
    'mutants-spirolo-model-4-of-19': { ...full, caught: 0, missed: 0, unviable: 100 },
    // The artifact holds no outcomes.json.
    'mutants-spirolo-rules-0-of-10': undefined,
    // A shard of another split does not stand in for a planned one.
    'mutants-spirolo-inputs-0-of-40': full,
  });
  const rows = summary.split('\n');
  assert.ok(rows.includes('| spirolo | 4/4 | 400 | 160 | 200 | 40 | 0 |'), summary);
  assert.ok(rows.includes('| spirolo-model | 17/19 (incomplete) | 1700 | 680 | 850 | 170 | 0 |'), summary);
  assert.ok(rows.includes('| spirolo-rules | 9/10 (incomplete) | 900 | 360 | 450 | 90 | 0 |'), summary);
  assert.ok(rows.includes('| **Total** | 42/45 (incomplete) | 4200 | 1680 | 2100 | 420 | 0 |'), summary);
  const reason = 'Incomplete: 3 of 45 shards did not finish measuring, and their mutants are not counted.';
  assert.ok(summary.endsWith(`|\n\n${reason}\n`), summary);
  assert.equal(status, 1);
  assert.ok(stderr.includes(reason));
});

const inputs = {
  'mutants-spirolo-inputs-0-of-2': { ...finished, total_mutants: 112, caught: 105, missed: 1, unviable: 5, timeout: 1 },
  'mutants-spirolo-inputs-1-of-2': { ...finished, total_mutants: 111, caught: 108, missed: 1, unviable: 2, timeout: 0 },
};

test('a survivor in the gated scope that its crate does not accept fails the totals, named in the summary', () => {
  const { status, stderr, summary } = totals('spirolo-inputs', inputs, {
    survivors: {
      'mutants-spirolo-inputs-0-of-2': {
        missed: ['crates/spirolo-inputs/src/churn.rs:129:31: replace + with - in new_path'],
        timeout: ['crates/spirolo-inputs/src/churn.rs:40:9: replace += with *= in read_numstat'],
      },
      'mutants-spirolo-inputs-1-of-2': { missed: ['crates/spirolo-inputs/src/runs.rs:606:30: replace >= with < in whole_ms'] },
    },
  });
  const reason = 'Not accepted: 3 survivors in the gated scope are not on their crate\'s list in mutants/accepted.';
  assert.ok(summary.endsWith([
    '| **Total** | 2/2 | 223 | 213 | 2 | 7 | 1 |',
    '',
    reason,
    '',
    '- spirolo-inputs: `crates/spirolo-inputs/src/churn.rs:129:31: replace + with - in new_path` (missed)',
    '- spirolo-inputs: `crates/spirolo-inputs/src/churn.rs:40:9: replace += with *= in read_numstat` (timeout)',
    '- spirolo-inputs: `crates/spirolo-inputs/src/runs.rs:606:30: replace >= with < in whole_ms` (missed)',
    '',
  ].join('\n')), summary);
  assert.equal(status, 1);
  assert.ok(stderr.includes(reason));
  assert.ok(stderr.includes('replace >= with < in whole_ms'), 'the log names the survivors too');
});

test('a survivor its crate accepts does not fail the totals, wherever its line and column moved', () => {
  const { status, summary } = totals('spirolo-inputs', inputs, {
    survivors: {
      'mutants-spirolo-inputs-0-of-2': { missed: ['crates/spirolo-inputs/src/churn.rs:129:31: replace + with * in new_path'] },
      'mutants-spirolo-inputs-1-of-2': { timeout: ['crates/spirolo-inputs/src/runs.rs:606:30: replace >= with < in whole_ms'] },
    },
    accepted: {
      spirolo: '',
      'spirolo-inputs': [
        '# Accepted survivors of spirolo-inputs.',
        '',
        'crates/spirolo-inputs/src/churn.rs: replace + with * in new_path # equivalent: the { goes to the old side, which is discarded',
        'crates/spirolo-inputs/src/runs.rs: replace >= with < in whole_ms # slow: a timeout, not a miss',
        '',
      ].join('\n'),
    },
  });
  assert.ok(summary.endsWith('| **Total** | 2/2 | 223 | 213 | 2 | 7 | 1 |\n'), summary);
  assert.equal(status, 0);
});

test('a survivor outside the gated scope is counted and does not fail the totals', () => {
  const full = { ...finished, total_mutants: 100, caught: 90, missed: 3, unviable: 7, timeout: 0 };
  const { status, summary } = totals('', Object.fromEntries(shardPlan().map(({ crate, shard, shards }) => [`mutants-${crate}-${shard}-of-${shards}`, full])), {
    survivors: {
      // In the binary crate lsp.rs is not gated.
      'mutants-spirolo-0-of-4': { missed: ['crates/spirolo/src/lsp.rs:88:5: replace publish -> bool with true'] },
      'mutants-spirolo-model-0-of-19': { missed: ['crates/spirolo-model/src/lib.rs:12:5: delete ! in visible'] },
      'mutants-spirolo-rules-9-of-10': { timeout: ['crates/spirolo-rules/src/lib.rs:7:9: replace < with <= in limit'] },
    },
  });
  assert.ok(summary.endsWith('| **Total** | 45/45 | 4500 | 4050 | 135 | 315 | 0 |\n'), summary);
  assert.equal(status, 0);
});

test('in spirolo a survivor in the command bodies, the run ledger or the input readers fails the totals, one elsewhere is only counted', () => {
  const binary = Object.fromEntries(shardPlan('spirolo').map(({ crate, shard, shards }) => [`mutants-${crate}-${shard}-of-${shards}`, { ...finished, total_mutants: 100, caught: 90, missed: 1, unviable: 9, timeout: 0 }]));
  const { status, summary } = totals('spirolo', binary, {
    survivors: {
      'mutants-spirolo-0-of-4': { missed: ['crates/spirolo/src/inputs.rs:227:67: replace && with || in walk_matching'] },
      'mutants-spirolo-1-of-4': { missed: ['crates/spirolo/src/ledger.rs:59:50: replace > with >= in ingest'] },
      'mutants-spirolo-2-of-4': { missed: ['crates/spirolo/src/lsp.rs:88:5: replace publish -> bool with true'] },
      'mutants-spirolo-3-of-4': { missed: ['crates/spirolo/src/lib.rs:746:36: replace || with && in ratchet'] },
    },
  });
  assert.ok(summary.endsWith([
    '',
    'Not accepted: 3 survivors in the gated scope are not on their crate\'s list in mutants/accepted.',
    '',
    '- spirolo: `crates/spirolo/src/inputs.rs:227:67: replace && with || in walk_matching` (missed)',
    '- spirolo: `crates/spirolo/src/ledger.rs:59:50: replace > with >= in ingest` (missed)',
    '- spirolo: `crates/spirolo/src/lib.rs:746:36: replace || with && in ratchet` (missed)',
    '',
  ].join('\n')), summary);
  assert.equal(status, 1);
});

test('in spirolo-frameworks a survivor in the Playwright or Vitest recogniser fails the totals, one elsewhere is only counted', () => {
  const frameworks = Object.fromEntries(shardPlan('spirolo-frameworks').map(({ crate, shard, shards }) => [`mutants-${crate}-${shard}-of-${shards}`, { ...finished, total_mutants: 100, caught: 90, missed: 1, unviable: 9, timeout: 0 }]));
  const { status, summary } = totals('spirolo-frameworks', frameworks, {
    survivors: {
      'mutants-spirolo-frameworks-1-of-5': { missed: ['crates/spirolo-frameworks/src/analysis.rs:619:22: replace == with != in jsx_text'] },
      'mutants-spirolo-frameworks-3-of-5': { missed: ['crates/spirolo-frameworks/src/playwright.rs:512:5: replace is_hook -> bool with false'] },
      'mutants-spirolo-frameworks-4-of-5': { missed: ['crates/spirolo-frameworks/src/vitest.rs:667:9: delete match arm "bench" in base_info'] },
    },
  });
  assert.ok(summary.endsWith([
    '',
    'Not accepted: 2 survivors in the gated scope are not on their crate\'s list in mutants/accepted.',
    '',
    '- spirolo-frameworks: `crates/spirolo-frameworks/src/playwright.rs:512:5: replace is_hook -> bool with false` (missed)',
    '- spirolo-frameworks: `crates/spirolo-frameworks/src/vitest.rs:667:9: delete match arm "bench" in base_info` (missed)',
    '',
  ].join('\n')), summary);
  assert.equal(status, 1);
});

test('in spirolo-model a survivor in the config reader or the flake collector fails the totals, one elsewhere is only counted', () => {
  const model = Object.fromEntries(shardPlan('spirolo-model').map(({ crate, shard, shards }) => [`mutants-${crate}-${shard}-of-${shards}`, { ...finished, total_mutants: 100, caught: 90, missed: 1, unviable: 9, timeout: 0 }]));
  const { status, summary } = totals('spirolo-model', model, {
    survivors: {
      'mutants-spirolo-model-0-of-19': { missed: ['crates/spirolo-model/src/lib.rs:12:5: delete ! in visible'] },
      'mutants-spirolo-model-7-of-19': { missed: ['crates/spirolo-model/src/config_reader.rs:975:5: replace truth_under_ci -> Option<bool> with Some(true)'] },
      'mutants-spirolo-model-9-of-19': { missed: ['crates/spirolo-model/src/flake.rs:829:9: replace Collector<\'_>::is_crypto -> bool with true'] },
    },
  });
  assert.ok(summary.endsWith([
    '',
    'Not accepted: 2 survivors in the gated scope are not on their crate\'s list in mutants/accepted.',
    '',
    '- spirolo-model: `crates/spirolo-model/src/config_reader.rs:975:5: replace truth_under_ci -> Option<bool> with Some(true)` (missed)',
    '- spirolo-model: `crates/spirolo-model/src/flake.rs:829:9: replace Collector<\'_>::is_crypto -> bool with true` (missed)',
    '',
  ].join('\n')), summary);
  assert.equal(status, 1);
});

test('an accepted survivor that no longer survives is reported as stale, and does not fail the totals', () => {
  const { status, summary } = totals('spirolo-inputs', inputs, {
    survivors: { 'mutants-spirolo-inputs-0-of-2': { missed: ['crates/spirolo-inputs/src/churn.rs:129:31: replace + with * in new_path'] } },
    accepted: {
      spirolo: '',
      'spirolo-inputs': [
        'crates/spirolo-inputs/src/churn.rs: replace + with * in new_path # equivalent: the { goes to the old side, which is discarded',
        'crates/spirolo-inputs/src/runs.rs: replace > with >= in whole_ms # equivalent: 0 rounds to 0 either way',
        '',
      ].join('\n'),
    },
  });
  assert.ok(summary.endsWith([
    '| **Total** | 2/2 | 223 | 213 | 2 | 7 | 1 |',
    '',
    'Stale: 1 accepted survivor was caught or is gone; its line can be removed from mutants/accepted.',
    '',
    '- spirolo-inputs: `crates/spirolo-inputs/src/runs.rs: replace > with >= in whole_ms`',
    '',
  ].join('\n')), summary);
  assert.equal(status, 0);
});

test('a line of a list that gives no reason fails the totals, even when it matches a survivor', () => {
  const { status, stderr, summary } = totals('spirolo-inputs', inputs, {
    survivors: {
      'mutants-spirolo-inputs-0-of-2': { missed: ['crates/spirolo-inputs/src/churn.rs:129:31: replace + with * in new_path'] },
      'mutants-spirolo-inputs-1-of-2': { missed: ['crates/spirolo-inputs/src/runs.rs:606:30: replace > with >= in whole_ms'] },
    },
    accepted: {
      spirolo: '',
      'spirolo-inputs': [
        '# Accepted survivors of spirolo-inputs.',
        'crates/spirolo-inputs/src/churn.rs: replace + with * in new_path',
        // Spaces after the separator are no reason either.
        'crates/spirolo-inputs/src/runs.rs: replace > with >= in whole_ms #   ',
        '',
      ].join('\n'),
    },
  });
  const reason = [
    'Unreadable list: each line of mutants/accepted is `<file>: <description> # <reason>`.',
    '',
    '- mutants/accepted/spirolo-inputs.txt line 2 gives no reason: `crates/spirolo-inputs/src/churn.rs: replace + with * in new_path`',
    '- mutants/accepted/spirolo-inputs.txt line 3 gives no reason: `crates/spirolo-inputs/src/runs.rs: replace > with >= in whole_ms #   `',
  ].join('\n');
  assert.ok(summary.endsWith(`| **Total** | 2/2 | 223 | 213 | 2 | 7 | 1 |\n\n${reason}\n`), summary);
  assert.equal(status, 1);
  assert.ok(stderr.includes(reason));
});

test('a list is read whole, so a line without a reason fails the totals with no survivor in the run', () => {
  const { status, summary } = totals('spirolo', {
    'mutants-spirolo-0-of-4': finished, 'mutants-spirolo-1-of-4': finished, 'mutants-spirolo-2-of-4': finished,
    'mutants-spirolo-3-of-4': finished,
  }, { accepted: { spirolo: 'crates/spirolo/src/mcp.rs: replace serve -> u8 with 0\n' } });
  assert.ok(summary.includes('\n- mutants/accepted/spirolo.txt line 1 gives no reason: `crates/spirolo/src/mcp.rs: replace serve -> u8 with 0`\n'), summary);
  assert.equal(status, 1);
});

test('an accepted survivor outside the gated scope, which a pull request may list, is not called stale', () => {
  const { status, summary } = totals('spirolo', {
    'mutants-spirolo-0-of-4': finished, 'mutants-spirolo-1-of-4': finished, 'mutants-spirolo-2-of-4': finished,
    'mutants-spirolo-3-of-4': finished,
  }, {
    survivors: { 'mutants-spirolo-1-of-4': { missed: ['crates/spirolo/src/lsp.rs:88:5: replace publish -> bool with true'] } },
    accepted: { spirolo: 'crates/spirolo/src/lsp.rs: replace publish -> bool with true # equivalent: the client ignores the reply\n' },
  });
  assert.ok(!summary.includes('Stale'), summary);
  assert.equal(status, 0);
});

test('the list of a crate outside the gated scope is read too: a line without a reason fails, a stale line is reported', () => {
  const model = Object.fromEntries(shardPlan('spirolo-model').map(({ crate, shard, shards }) => [`mutants-${crate}-${shard}-of-${shards}`, finished]));
  const { status, summary } = totals('spirolo-model', model, {
    survivors: { 'mutants-spirolo-model-3-of-19': { missed: ['crates/spirolo-model/src/lib.rs:12:5: delete ! in visible'] } },
    accepted: {
      'spirolo-model': [
        'crates/spirolo-model/src/lib.rs: delete ! in visible # equivalent: both arms return the same set',
        'crates/spirolo-model/src/lib.rs: replace < with <= in limit',
        'crates/spirolo-model/src/lib.rs: replace depth -> usize with 1 # slow: a timeout, not a miss',
        '',
      ].join('\n'),
    },
  });
  assert.ok(summary.includes('\n- mutants/accepted/spirolo-model.txt line 2 gives no reason: `crates/spirolo-model/src/lib.rs: replace < with <= in limit`\n'), summary);
  assert.ok(summary.endsWith('\n- spirolo-model: `crates/spirolo-model/src/lib.rs: replace depth -> usize with 1`\n'), summary);
  assert.ok(!summary.includes('delete ! in visible`\n'), summary);
  assert.equal(status, 1);
});

test('a gated crate with a shard missing still fails the totals, and calls none of its accepted survivors stale', () => {
  const { status, summary } = totals('spirolo-inputs', { 'mutants-spirolo-inputs-0-of-2': inputs['mutants-spirolo-inputs-0-of-2'] }, {
    accepted: {
      spirolo: '',
      // Its survivor may be in the shard that did not report.
      'spirolo-inputs': 'crates/spirolo-inputs/src/runs.rs: replace > with >= in whole_ms # equivalent: 0 rounds to 0 either way\n',
    },
  });
  assert.ok(summary.endsWith('\n\nIncomplete: 1 of 2 shards did not finish measuring, and their mutants are not counted.\n'), summary);
  assert.ok(!summary.includes('Stale'), summary);
  assert.equal(status, 1);
});

test('a survivor in a shard that reported is named even when another shard of its crate did not', () => {
  const { status, summary } = totals('spirolo-inputs', { 'mutants-spirolo-inputs-0-of-2': inputs['mutants-spirolo-inputs-0-of-2'] }, {
    survivors: { 'mutants-spirolo-inputs-0-of-2': { missed: ['crates/spirolo-inputs/src/runs.rs:241:49: replace && with || in read_junit_xml'] } },
  });
  assert.ok(summary.endsWith([
    '',
    'Incomplete: 1 of 2 shards did not finish measuring, and their mutants are not counted.',
    '',
    'Not accepted: 1 survivor in the gated scope is not on its crate\'s list in mutants/accepted.',
    '',
    '- spirolo-inputs: `crates/spirolo-inputs/src/runs.rs:241:49: replace && with || in read_junit_xml` (missed)',
    '',
  ].join('\n')), summary);
  assert.equal(status, 1);
});

test('in spirolo-report a survivor in the check, sidebar or impact renderer fails the totals, one elsewhere is only counted', () => {
  const report = Object.fromEntries(shardPlan('spirolo-report').map(({ crate, shard, shards }) => [`mutants-${crate}-${shard}-of-${shards}`, { ...finished, total_mutants: 100, caught: 90, missed: 1, unviable: 9, timeout: 0 }]));
  const { status, summary } = totals('spirolo-report', report, {
    survivors: {
      'mutants-spirolo-report-0-of-5': { missed: ['crates/spirolo-report/src/findings.rs:341:5: replace tier -> u8 with 0'] },
      'mutants-spirolo-report-1-of-5': { missed: ['crates/spirolo-report/src/score.rs:210:5: replace grade -> char with \'A\''] },
      'mutants-spirolo-report-2-of-5': { missed: ['crates/spirolo-report/src/impact.rs:197:5: replace hundredths -> f64 with 0.0'] },
      'mutants-spirolo-report-4-of-5': { timeout: ['crates/spirolo-report/src/sidebar.rs:657:21: replace > with >= in mutation'] },
    },
  });
  assert.ok(summary.endsWith([
    '',
    'Not accepted: 3 survivors in the gated scope are not on their crate\'s list in mutants/accepted.',
    '',
    '- spirolo-report: `crates/spirolo-report/src/findings.rs:341:5: replace tier -> u8 with 0` (missed)',
    '- spirolo-report: `crates/spirolo-report/src/impact.rs:197:5: replace hundredths -> f64 with 0.0` (missed)',
    '- spirolo-report: `crates/spirolo-report/src/sidebar.rs:657:21: replace > with >= in mutation` (timeout)',
    '',
  ].join('\n')), summary);
  assert.equal(status, 1);
});

test('each gated crate has a committed list, and every line of it gives a reason', () => {
  // The real lists, read from the repository root, over a run in which nothing survived.
  const cwd = mkdtempSync(join(tmpdir(), 'spirolo-mutants-'));
  try {
    for (const { crate, shard, shards } of shardPlan()) {
      const name = join(cwd, `mutants-${crate}-${shard}-of-${shards}`);
      mkdirSync(name);
      writeFileSync(join(name, 'outcomes.json'), JSON.stringify(finished));
      for (const kind of ['missed', 'timeout']) writeFileSync(join(name, `${kind}.txt`), '');
    }
    const result = spawnSync(process.execPath, [script, 'totals', cwd], {
      cwd: fileURLToPath(new URL('../..', import.meta.url)), encoding: 'utf8', env: { ...process.env, CRATE: '', GITHUB_STEP_SUMMARY: '' },
    });
    assert.equal(result.stderr, '');
    assert.equal(result.status, 0, result.stdout);
    assert.doesNotMatch(result.stdout, /Unreadable list/);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('one survivor that is not accepted is named in the singular', () => {
  const { status, summary } = totals('spirolo', {
    'mutants-spirolo-0-of-4': finished, 'mutants-spirolo-1-of-4': finished, 'mutants-spirolo-2-of-4': finished,
    'mutants-spirolo-3-of-4': finished,
  }, { survivors: { 'mutants-spirolo-2-of-4': { missed: ['crates/spirolo/src/mcp.rs:310:9: delete ! in serve'] } } });
  assert.ok(summary.endsWith([
    '',
    'Not accepted: 1 survivor in the gated scope is not on its crate\'s list in mutants/accepted.',
    '',
    '- spirolo: `crates/spirolo/src/mcp.rs:310:9: delete ! in serve` (missed)',
    '',
  ].join('\n')), summary);
  assert.equal(status, 1);
});

// Runs `survivors` over one mutants.out directory, as an in-diff run leaves it: `survivors`
// gives its missed.txt and timeout.txt lines, or `null` for a run that wrote no mutants.out;
// `accepted` gives the lists under mutants/accepted, by crate.
function survivors({ missed = [], timeout = [] } = {}, { accepted = { spirolo: '', 'spirolo-inputs': '' }, written = true } = {}) {
  const cwd = mkdtempSync(join(tmpdir(), 'spirolo-mutants-'));
  try {
    if (written) {
      mkdirSync(join(cwd, 'mutants.out'));
      for (const [kind, lines] of Object.entries({ missed, timeout })) {
        writeFileSync(join(cwd, `mutants.out/${kind}.txt`), lines.map(line => `${line}\n`).join(''));
      }
    }
    mkdirSync(join(cwd, 'mutants/accepted'), { recursive: true });
    for (const [listed, text] of Object.entries(accepted)) writeFileSync(join(cwd, `mutants/accepted/${listed}.txt`), text);
    const summary = join(cwd, 'summary.md');
    writeFileSync(summary, '');
    const result = spawnSync(process.execPath, [script, 'survivors', 'mutants.out'], {
      cwd, encoding: 'utf8', env: { ...process.env, GITHUB_STEP_SUMMARY: summary },
    });
    return { status: result.status, stderr: result.stderr, summary: readFileSync(summary, 'utf8') };
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
}

test('in a diff, a survivor in any crate that its crate does not accept fails, named in the summary', () => {
  const { status, stderr, summary } = survivors({
    missed: [
      // A crate with no list accepts nothing.
      'crates/spirolo-model/src/lib.rs:12:5: delete ! in visible',
      // Outside the weekly run's gated scope, but in the lines the diff changed.
      'crates/spirolo/src/lsp.rs:88:5: replace publish -> bool with true',
    ],
    timeout: ['crates/spirolo-inputs/src/churn.rs:40:9: replace += with *= in read_numstat'],
  });
  const reason = 'Not accepted: 3 survivors are not on their crate\'s list in mutants/accepted.';
  assert.equal(summary, [
    '### Survivors',
    '',
    reason,
    '',
    '- spirolo-model: `crates/spirolo-model/src/lib.rs:12:5: delete ! in visible` (missed)',
    '- spirolo: `crates/spirolo/src/lsp.rs:88:5: replace publish -> bool with true` (missed)',
    '- spirolo-inputs: `crates/spirolo-inputs/src/churn.rs:40:9: replace += with *= in read_numstat` (timeout)',
    '',
  ].join('\n'));
  assert.equal(status, 1);
  assert.ok(stderr.includes(reason));
  assert.ok(stderr.includes('delete ! in visible'), 'the log names the survivors too');
});

test('in a diff, survivors their crates accept pass, wherever their line and column moved', () => {
  const { status, summary } = survivors({
    missed: ['crates/spirolo-inputs/src/churn.rs:131:31: replace + with * in new_path'],
    timeout: ['crates/spirolo/src/lsp.rs:90:5: replace publish -> bool with true'],
  }, {
    accepted: {
      spirolo: 'crates/spirolo/src/lsp.rs: replace publish -> bool with true # slow: a timeout, not a miss\n',
      'spirolo-inputs': 'crates/spirolo-inputs/src/churn.rs: replace + with * in new_path # equivalent: the { goes to the old side, which is discarded\n',
    },
  });
  assert.equal(summary, "### Survivors\n\n2 survivors, each on its crate's list in mutants/accepted.\n");
  assert.equal(status, 0);
});

test('in a diff, a run with no survivor passes, and so does one that tested no mutant', () => {
  const none = survivors();
  assert.equal(none.summary, '### Survivors\n\nNo survivor.\n');
  assert.equal(none.status, 0);
  // The run step already passed only because the diff changes no mutable Rust line.
  const untested = survivors({}, { written: false });
  assert.equal(untested.summary, '### Survivors\n\nNo survivor: no mutant was tested.\n');
  assert.equal(untested.status, 0);
});

test('in a diff, a line of a list that gives no reason fails, even when it matches the survivor', () => {
  const { status, summary } = survivors({ missed: ['crates/spirolo-inputs/src/churn.rs:131:31: replace + with * in new_path'] }, {
    accepted: { spirolo: '', 'spirolo-inputs': 'crates/spirolo-inputs/src/churn.rs: replace + with * in new_path\n' },
  });
  assert.equal(summary, [
    '### Survivors',
    '',
    'Unreadable list: each line of mutants/accepted is `<file>: <description> # <reason>`.',
    '',
    '- mutants/accepted/spirolo-inputs.txt line 1 gives no reason: `crates/spirolo-inputs/src/churn.rs: replace + with * in new_path`',
    '',
  ].join('\n'));
  assert.equal(status, 1);
});

test('in a diff, one survivor is named in the singular', () => {
  const line = 'crates/spirolo-inputs/src/churn.rs:131:31: replace + with * in new_path';
  assert.equal(survivors({ missed: [line] }).summary, [
    '### Survivors',
    '',
    'Not accepted: 1 survivor is not on its crate\'s list in mutants/accepted.',
    '',
    `- spirolo-inputs: \`${line}\` (missed)`,
    '',
  ].join('\n'));
  const listed = survivors({ missed: [line] }, {
    accepted: { 'spirolo-inputs': 'crates/spirolo-inputs/src/churn.rs: replace + with * in new_path # equivalent: the { goes to the old side\n' },
  });
  assert.equal(listed.summary, "### Survivors\n\n1 survivor, on its crate's list in mutants/accepted.\n");
});
