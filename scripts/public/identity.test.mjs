import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./identity.mjs', import.meta.url));

// Git with none of the variables a hook or an outer run sets, so it reads only the given repository.
const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_')));
const git = (cwd, ...args) => execFileSync('git', args, { cwd, env, encoding: 'utf8' });

// A repository holding the given files, under a fresh temporary directory.
function repository(files) {
  const root = mkdtempSync(join(tmpdir(), 'spirolo-identity-'));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(join(root, path, '..'), { recursive: true });
    writeFileSync(join(root, path), text);
  }
  git(root, 'init', '--quiet');
  return root;
}

// A stand-in for the spirolo binary: a script that runs `body` with `root` (the directory it
// was given), `format` and `print`, and exits with what `body` returns.
function binary(dir, name, body) {
  const path = join(dir, name);
  writeFileSync(path, [
    `#!${process.execPath}`,
    'const [, , command, root, ...flags] = process.argv;',
    "if (command !== 'check' || !flags.includes('--all')) process.exit(99);",
    "const format = flags[flags.indexOf('--format') + 1];",
    'const print = (text) => process.stdout.write(text);',
    `process.exitCode = ((root, format, print) => { ${body} })(root, format, print) ?? 0;`,
    '',
  ].join('\n'));
  chmodSync(path, 0o755);
  return path;
}

function compare(root, base, head) {
  const result = spawnSync(process.execPath, [script, 'compare', base, head], { cwd: root, env, encoding: 'utf8' });
  return { status: result.status, stdout: result.stdout, stderr: result.stderr };
}

// Two crates with fixtures, and a fixtures folder that holds a file, not a directory.
const fixtures = {
  'crates/a/tests/fixtures/one/package.json': '{}\n',
  'crates/a/tests/fixtures/two/package.json': '{}\n',
  'crates/b/tests/fixtures/three/src/x.test.ts': '\n',
  'crates/b/tests/fixtures/notes.json': '{}\n',
};

test('two binaries that print the same bytes and exit the same on every fixture match: two runs per fixture', () => {
  const root = repository(fixtures);
  try {
    const same = "print(`${format} ${root.split('/').pop()}\\n`); return root.endsWith('two') ? 1 : 0;";
    const { status, stdout } = compare(root, binary(root, 'base', same), binary(root, 'head', same));
    assert.equal(status, 0);
    assert.match(stdout, /^6 runs matched \(3 fixtures, json and sarif\)\.$/m);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('a repository with no fixture directory fails the comparison: nothing was compared', () => {
  const root = repository({ 'crates/a/src/lib.rs': '\n', 'crates/b/tests/fixtures/notes.json': '{}\n' });
  try {
    const same = "print('{}\\n');";
    const { status, stdout, stderr } = compare(root, binary(root, 'base', same), binary(root, 'head', same));
    assert.equal(status, 1);
    assert.doesNotMatch(stdout, /runs matched/);
    assert.match(stderr, /^no directory under crates\/\*\/tests\/fixtures\/: nothing to compare$/m);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('the first run whose stdout differs fails the comparison, naming its fixture and format, with a diff', () => {
  const root = repository(fixtures);
  try {
    const base = binary(root, 'base', 'print(`{\\n  "message": "a test without assertions"\\n}\\n`);');
    const head = binary(root, 'head',
      "print(`{\\n  \"message\": \"a test without ${format === 'sarif' && root.endsWith('three') ? 'an assertion' : 'assertions'}\"\\n}\\n`);");
    const { status, stdout, stderr } = compare(root, base, head);
    assert.equal(status, 1);
    assert.doesNotMatch(stdout, /runs matched/);
    assert.match(stderr, /^crates\/b\/tests\/fixtures\/three, --format sarif: stdout differs$/m);
    assert.match(stderr, /^-  "message": "a test without assertions"$/m);
    assert.match(stderr, /^\+  "message": "a test without an assertion"$/m);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('a run that prints the same bytes but exits differently fails the comparison, naming both exit codes', () => {
  const root = repository(fixtures);
  try {
    const base = binary(root, 'base', "print('{}\\n'); return root.endsWith('one') ? 1 : 0;");
    const head = binary(root, 'head', "print('{}\\n'); return 0;");
    const { status, stdout, stderr } = compare(root, base, head);
    assert.equal(status, 1);
    assert.doesNotMatch(stdout, /runs matched/);
    assert.match(stderr, /^crates\/a\/tests\/fixtures\/one, --format json: exit code 1 at base, exit code 0 at head$/m);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('two runs killed by different signals fail the comparison, naming both signals', () => {
  const root = repository(fixtures);
  try {
    const base = binary(root, 'base', "process.kill(process.pid, 'SIGTERM');");
    const head = binary(root, 'head', "process.kill(process.pid, 'SIGKILL');");
    const { status, stdout, stderr } = compare(root, base, head);
    assert.equal(status, 1);
    assert.doesNotMatch(stdout, /runs matched/);
    assert.match(stderr, /^crates\/a\/tests\/fixtures\/one, --format json: killed by SIGTERM at base, killed by SIGKILL at head$/m);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('outputs are compared as bytes: two invalid UTF-8 bytes that would both decode to U+FFFD differ', () => {
  const root = repository(fixtures);
  try {
    const base = binary(root, 'base', "process.stdout.write(Buffer.from([0x7b, 0xff, 0x7d, 0x0a]));");
    const head = binary(root, 'head', "process.stdout.write(Buffer.from([0x7b, 0xfe, 0x7d, 0x0a]));");
    const { status, stderr } = compare(root, base, head);
    assert.equal(status, 1);
    assert.match(stderr, /^crates\/a\/tests\/fixtures\/one, --format json: stdout differs$/m);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('a binary that cannot be started fails the comparison, naming it', () => {
  const root = repository(fixtures);
  try {
    const head = binary(root, 'head', "print('{}\\n');");
    const { status, stderr } = compare(root, join(root, 'missing'), head);
    assert.equal(status, 1);
    assert.match(stderr, new RegExp(`^cannot run ${join(root, 'missing')}: .*ENOENT`, 'm'));
    assert.doesNotMatch(stderr, /TypeError/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

// A stand-in for cargo on PATH: `cargo build` logs its directory, CARGO_TARGET_DIR and
// arguments to `log`, writes into the target directory a spirolo that prints the tree's
// `message.txt`, and prints the compiler-artifact line cargo prints for it under
// --message-format=json.
function cargo(dir, log) {
  const bin = join(dir, 'bin');
  mkdirSync(bin);
  writeFileSync(join(bin, 'cargo'), [
    `#!${process.execPath}`,
    "const { appendFileSync, chmodSync, mkdirSync, readFileSync, writeFileSync } = require('node:fs');",
    "const { join } = require('node:path');",
    "if (process.argv[2] !== 'build') process.exit(101);",
    "const target = process.env.CARGO_TARGET_DIR || join(process.cwd(), 'target');",
    `appendFileSync(${JSON.stringify(log)}, JSON.stringify({ cwd: process.cwd(), target, args: process.argv.slice(2) }) + '\\n');`,
    "const message = readFileSync('message.txt', 'utf8');",
    "const executable = join(target, 'debug', 'spirolo');",
    "mkdirSync(join(target, 'debug'), { recursive: true });",
    `writeFileSync(executable, '#!${process.execPath}\\nprocess.stdout.write(' + JSON.stringify(message) + ');\\n');`,
    "chmodSync(executable, 0o755);",
    "console.log(JSON.stringify({ reason: 'compiler-artifact', target: { name: 'spirolo', kind: ['bin'] }, executable }));",
    "console.log(JSON.stringify({ reason: 'build-finished', success: true }));",
    '',
  ].join('\n'));
  chmodSync(join(bin, 'cargo'), 0o755);
  return bin;
}

// Runs identity with the stand-in cargo first on PATH, no CARGO_TARGET_DIR unless `extra`
// sets one, and `tmp` as the temporary directory, so the base build's cache stays inside the
// test's scratch directory.
function identity(root, bin, tmp, args, extra = {}) {
  const path = `${bin}:${process.env.PATH}`;
  const withCargo = Object.fromEntries(Object.entries({ ...env, PATH: path, TMPDIR: tmp }).filter(([key]) => key !== 'CARGO_TARGET_DIR'));
  Object.assign(withCargo, extra);
  const result = spawnSync(process.execPath, [script, ...args], { cwd: root, env: withCargo, encoding: 'utf8' });
  return { status: result.status, stdout: result.stdout, stderr: result.stderr };
}

// A repository with the fixtures and a message.txt committed, and target/ ignored.
function committed() {
  const root = repository({ ...fixtures, 'message.txt': '{}\n', '.gitignore': '/target\n' });
  git(root, 'add', '.');
  git(root, '-c', 'user.name=t', '-c', 'user.email=t@example.com', 'commit', '--quiet', '-m', 'base');
  return root;
}

test('identity builds the base ref in its own worktree and target directory, and leaves the working tree as it was', () => {
  const root = committed();
  const scratch = mkdtempSync(join(tmpdir(), 'spirolo-identity-cargo-'));
  try {
    const log = join(scratch, 'builds.jsonl');
    const status = git(root, 'status', '--porcelain', '--ignored');
    const result = identity(root, cargo(scratch, log), scratch, ['HEAD']);
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /^6 runs matched \(3 fixtures, json and sarif\)\.$/m);

    const builds = readFileSync(log, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
    assert.equal(builds.length, 2);
    for (const build of builds) assert.ok(build.args.includes('--locked'), `${build.cwd} builds with its committed lockfile`);
    const [base] = builds.filter((build) => build.cwd !== realpathSync(root));
    assert.ok(base, 'one build runs outside the working tree');
    assert.ok(!base.target.startsWith(realpathSync(root)), `the base target ${base.target} is outside the working tree`);
    assert.ok(!base.cwd.startsWith(realpathSync(root)), `the base worktree ${base.cwd} is outside the working tree`);

    // The head build's target/ is the only new path, and the base worktree is gone.
    assert.equal(git(root, 'status', '--porcelain', '--ignored'), `${status}!! target/\n`);
    assert.equal(git(root, 'worktree', 'list', '--porcelain').match(/^worktree /gm).length, 1);
    assert.ok(!existsSync(base.cwd), 'the base worktree is removed');
  } finally {
    rmSync(root, { recursive: true, force: true });
    rmSync(scratch, { recursive: true, force: true });
  }
});

test('identity fails when the working tree prints otherwise than the base, even with CARGO_TARGET_DIR set', () => {
  const root = committed();
  const scratch = mkdtempSync(join(tmpdir(), 'spirolo-identity-cargo-'));
  try {
    const log = join(scratch, 'builds.jsonl');
    const target = join(scratch, 'target');
    writeFileSync(join(root, 'message.txt'), '{"changed": true}\n');
    const { status, stdout, stderr } = identity(root, cargo(scratch, log), scratch, ['HEAD'], { CARGO_TARGET_DIR: target });
    assert.equal(status, 1);
    assert.doesNotMatch(stdout, /runs matched/);
    assert.match(stderr, /^crates\/a\/tests\/fixtures\/one, --format json: stdout differs$/m);
    assert.match(stderr, /^-\{\}$/m);
    assert.match(stderr, /^\+\{"changed": true\}$/m);

    // The working tree builds into CARGO_TARGET_DIR, and the base into a directory of its own.
    const builds = readFileSync(log, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
    const [base, head] = [false, true].map((own) => builds.find((build) => (build.cwd === realpathSync(root)) === own));
    assert.equal(head.target, target);
    assert.notEqual(base.target, target);
  } finally {
    rmSync(root, { recursive: true, force: true });
    rmSync(scratch, { recursive: true, force: true });
  }
});

test('a base ref that names no commit fails before anything is built, saying so', () => {
  const root = committed();
  const scratch = mkdtempSync(join(tmpdir(), 'spirolo-identity-cargo-'));
  try {
    const log = join(scratch, 'builds.jsonl');
    const { status, stderr } = identity(root, cargo(scratch, log), scratch, ['no-such-ref']);
    assert.equal(status, 1);
    assert.match(stderr, /^identity: no-such-ref names no commit$/m);
    assert.doesNotMatch(stderr, /\n\s+at /, 'no stack trace');
    assert.ok(!existsSync(log), 'nothing is built');
  } finally {
    rmSync(root, { recursive: true, force: true });
    rmSync(scratch, { recursive: true, force: true });
  }
});

test('a base that does not build fails the run, saying so, and still removes its worktree', () => {
  const root = committed();
  const scratch = mkdtempSync(join(tmpdir(), 'spirolo-identity-cargo-'));
  try {
    // The stand-in cargo fails where there is no message.txt to build from.
    git(root, 'rm', '--quiet', 'message.txt');
    git(root, '-c', 'user.name=t', '-c', 'user.email=t@example.com', 'commit', '--quiet', '-m', 'no message');
    git(root, 'checkout', '--quiet', 'HEAD~1', '--', 'message.txt');
    const { status, stdout, stderr } = identity(root, cargo(scratch, join(scratch, 'builds.jsonl')), scratch, ['HEAD']);
    assert.equal(status, 1);
    assert.doesNotMatch(stdout, /runs matched/);
    assert.match(stderr, /^identity: cargo build failed in .*tree$/m);
    assert.equal(git(root, 'worktree', 'list', '--porcelain').match(/^worktree /gm).length, 1);
  } finally {
    rmSync(root, { recursive: true, force: true });
    rmSync(scratch, { recursive: true, force: true });
  }
});
