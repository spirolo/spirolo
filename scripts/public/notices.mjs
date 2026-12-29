// The crate table of THIRD_PARTY_NOTICES.md, from the locked dependencies.
//   node scripts/public/notices.mjs write   rewrite the table
//   node scripts/public/notices.mjs check   fail when the table and Cargo.lock disagree
// The rest of the file (corpus and fixture notices) is written by hand and left alone.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const FILE = 'THIRD_PARTY_NOTICES.md';
const HEAD = '| Crate | Version | Licence | Repository |\n| --- | --- | --- | --- |\n';

/** The rows for the crates `tree` lists, with the licence and repository `metadata` declares. */
export function rows(tree, metadata) {
  const compiled = new Set(tree.split('\n').map((line) => line.trim().split(' ').slice(0, 2).join(' ')));
  return metadata.packages
    .filter((crate) => crate.source !== null && compiled.has(`${crate.name} v${crate.version}`))
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.version < b.version ? -1 : 1))
    .map((crate) => `| ${crate.name} | ${crate.version} | ${crate.license ?? crate.license_file ?? 'not declared'} | ${crate.repository ?? 'not declared'} |\n`)
    .join('');
}

/** `text` with its crate table replaced. Throws when the table is not where it is expected. */
export function withTable(text, table) {
  const start = text.indexOf(HEAD);
  if (start < 0) throw new Error(`${FILE} has no crate table`);
  const from = start + HEAD.length;
  const end = text.indexOf('\n\n', from);
  if (end < 0) throw new Error(`the crate table of ${FILE} has no end`);
  return text.slice(0, from) + table + text.slice(end + 1);
}

function main(mode) {
  if (mode !== 'write' && mode !== 'check') throw new Error('usage: notices.mjs write|check');
  const cargo = (...args) => execFileSync('cargo', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  const tree = cargo('tree', '--locked', '--workspace', '-e', 'normal', '--target', 'all', '--prefix', 'none', '--format', '{p}');
  const metadata = JSON.parse(cargo('metadata', '--locked', '--format-version', '1'));
  const text = readFileSync(FILE, 'utf8');
  const next = withTable(text, rows(tree, metadata));
  if (mode === 'write') writeFileSync(FILE, next);
  else if (next !== text) throw new Error(`${FILE} does not match Cargo.lock: run \`node scripts/public/notices.mjs write\``);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv[2]);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
