// Proves a refactor changes no output (`just identity <base-ref>`).
//
//   node scripts/public/identity.mjs <base-ref>
//   node scripts/public/identity.mjs compare <base-binary> <head-binary>
//
// With a ref, it builds spirolo at that ref in a temporary git worktree, into its own target
// directory (spirolo-identity/target under the system's temporary directory, kept between
// runs so the dependencies build once), builds the working tree as `cargo build` does, then
// compares the two binaries as `compare` does. The base build never touches the working
// tree or its target directory, and the worktree is removed afterwards.
//
// `compare` runs both binaries with `check <fixture> --all --format json` and `--format sarif`
// on every directory directly under crates/*/tests/fixtures/ of the repository it is run in
// (both read the working tree's fixtures), and compares the stdout bytes and how each run ended
// (its exit code, or the signal that killed it). It stops at the first difference, naming the
// fixture and format, and fails when it finds no fixture to run.
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const FORMATS = ['json', 'sarif'];

// The environment without the variables a git hook sets, so git reads the repository it is
// run in. Both binaries run with it too, so they see one environment.
const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_')));
const git = (cwd, ...args) => execFileSync('git', args, { cwd, env, encoding: 'utf8' }).trim();

// Every directory directly under crates/*/tests/fixtures/, as a path from the root, sorted.
function fixtures(root) {
  const subdirectories = (path) => readdirSync(join(root, path), { withFileTypes: true })
    .filter((entry) => entry.isDirectory()).map((entry) => join(path, entry.name));
  return subdirectories('crates')
    .flatMap((crate) => {
      try {
        return subdirectories(join(crate, 'tests/fixtures'));
      } catch {
        return [];
      }
    })
    .sort();
}

// A unified diff of two outputs, labelled base and head.
function diff(format, before, after) {
  const dir = mkdtempSync(join(tmpdir(), 'spirolo-identity-diff-'));
  try {
    writeFileSync(join(dir, `base.${format}`), before);
    writeFileSync(join(dir, `head.${format}`), after);
    const result = spawnSync('git', ['diff', '--no-index', '--no-color', '--', `base.${format}`, `head.${format}`],
      { cwd: dir, env, encoding: 'utf8', maxBuffer: 1 << 30 });
    return result.stdout;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

// How a run ended: its exit code, or the signal that killed it (its exit code is then null).
const end = (result) => (result.signal ? `killed by ${result.signal}` : `exit code ${result.status}`);

function compare(base, head) {
  const root = git(process.cwd(), 'rev-parse', '--show-toplevel');
  const found = fixtures(root);
  if (found.length === 0) {
    console.error('no directory under crates/*/tests/fixtures/: nothing to compare');
    return 1;
  }
  let runs = 0;
  for (const fixture of found) {
    for (const format of FORMATS) {
      const args = ['check', join(root, fixture), '--all', '--format', format];
      const [before, after] = [base, head].map((binary) =>
        spawnSync(binary, args, { cwd: root, env, maxBuffer: 1 << 30 }));
      const failed = [[base, before], [head, after]].find(([, result]) => result.error);
      if (failed) {
        console.error(`cannot run ${failed[0]}: ${failed[1].error.message}`);
        return 1;
      }
      if (!before.stdout.equals(after.stdout)) {
        console.error(`${fixture}, --format ${format}: stdout differs`);
        console.error(diff(format, before.stdout, after.stdout));
        return 1;
      }
      const [atBase, atHead] = [before, after].map(end);
      if (atBase !== atHead) {
        console.error(`${fixture}, --format ${format}: ${atBase} at base, ${atHead} at head`);
        return 1;
      }
      runs += 1;
    }
  }
  console.log(`${runs} runs matched (${found.length} fixtures, ${FORMATS.join(' and ')}).`);
  return 0;
}

// Builds the spirolo binary in `dir` and returns its path, read from cargo's artifact messages.
function build(dir, extra = {}) {
  const result = spawnSync('cargo', ['build', '--locked', '-p', 'spirolo', '--bin', 'spirolo', '--message-format=json-render-diagnostics'],
    { cwd: dir, env: { ...process.env, ...extra }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1 << 30 });
  if (result.error) throw new Error(`cannot run cargo: ${result.error.message}`);
  if (result.status !== 0) throw new Error(`cargo build failed in ${dir}`);
  const artifact = result.stdout.split('\n').filter((line) => line.startsWith('{')).map((line) => JSON.parse(line))
    .find((message) => message.reason === 'compiler-artifact' && message.target.name === 'spirolo' && message.executable);
  if (!artifact) throw new Error(`cargo build in ${dir} named no spirolo binary`);
  return artifact.executable;
}

function identity(ref) {
  const root = git(process.cwd(), 'rev-parse', '--show-toplevel');
  const resolved = spawnSync('git', ['rev-parse', '--verify', '--quiet', '--end-of-options', `${ref}^{commit}`],
    { cwd: root, env, encoding: 'utf8' });
  if (resolved.status !== 0) throw new Error(`${ref} names no commit`);
  const commit = resolved.stdout.trim();
  const scratch = mkdtempSync(join(tmpdir(), 'spirolo-identity-'));
  const tree = join(scratch, 'tree');
  try {
    git(root, 'worktree', 'add', '--detach', '--quiet', tree, commit);
    const base = build(tree, { CARGO_TARGET_DIR: join(tmpdir(), 'spirolo-identity', 'target') });
    const head = build(root);
    return compare(base, head);
  } finally {
    // `prune` drops the worktree's record when `remove` could not (a half-made worktree).
    spawnSync('git', ['worktree', 'remove', '--force', tree], { cwd: root, env, stdio: 'ignore' });
    rmSync(scratch, { recursive: true, force: true });
    spawnSync('git', ['worktree', 'prune'], { cwd: root, env, stdio: 'ignore' });
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [command, ...rest] = process.argv.slice(2);
  if (command === 'compare' && rest.length === 2) process.exitCode = compare(...rest);
  else if (command && rest.length === 0) {
    try {
      process.exitCode = identity(command);
    } catch (error) {
      console.error(`identity: ${error.message}`);
      process.exitCode = 1;
    }
  }
  else {
    console.error('usage: node scripts/public/identity.mjs <base-ref>\n       node scripts/public/identity.mjs compare <base-binary> <head-binary>');
    process.exitCode = 2;
  }
}
