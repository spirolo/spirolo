import assert from 'node:assert/strict';
import { test } from 'node:test';
import { rows, withTable } from './notices.mjs';

const HEAD = '| Crate | Version | Licence | Repository |\n| --- | --- | --- | --- |\n';
const crate = (name, version, more = {}) => ({ name, version, source: 'registry', license: 'MIT', license_file: null, repository: `https://example.com/${name}`, ...more });

test('only compiled crates from a registry are listed, in name order', () => {
  const packages = [crate('zeta', '1.0.0'), crate('alpha', '2.1.0'), crate('dev-only', '1.0.0'), crate('spirolo', '0.1.0', { source: null })];
  const tree = 'spirolo v0.1.0 (/work/crates/spirolo)\nzeta v1.0.0\nalpha v2.1.0\nalpha v2.1.0 (*)\n';
  assert.equal(rows(tree, { packages }), '| alpha | 2.1.0 | MIT | https://example.com/alpha |\n| zeta | 1.0.0 | MIT | https://example.com/zeta |\n');
});

test('a locked version that is not compiled is left out', () => {
  assert.equal(rows('alpha v2.0.0\n', { packages: [crate('alpha', '1.0.0'), crate('alpha', '2.0.0')] }), '| alpha | 2.0.0 | MIT | https://example.com/alpha |\n');
});

test('a crate without a licence or repository field says so', () => {
  const packages = [crate('bare', '1.0.0', { license: null, repository: null }), crate('file', '1.0.0', { license: null, license_file: 'LICENSE.txt' })];
  assert.equal(rows('bare v1.0.0\nfile v1.0.0\n', { packages }), '| bare | 1.0.0 | not declared | not declared |\n| file | 1.0.0 | LICENSE.txt | https://example.com/file |\n');
});

test('the text around the table is kept as it is', () => {
  const text = `# Notices\n\n${HEAD}| old | 1 | MIT | x |\n\n## Fixtures\n\n| a | b |\n`;
  assert.equal(withTable(text, '| new | 2 | MIT | y |\n'), `# Notices\n\n${HEAD}| new | 2 | MIT | y |\n\n## Fixtures\n\n| a | b |\n`);
});

test('a file without the table is an error, not an empty table', () => {
  assert.throws(() => withTable('# Notices\n', ''), /no crate table/);
});
