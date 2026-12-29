import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { BASELINE, compare, measureSource, measureWorkspace, ruleNames } from './structure.mjs';

// The lines of each site a number counts in one source string.
const lines = (sites) => sites.map((site) => site.line);

test('a filesystem call site is a std::fs function, File::open or create, read_dir, or a Path query', () => {
  const source = [
    'use std::fs;',
    'fn load(path: &Path) -> String {',
    '    let text = fs::read_to_string(path).unwrap();',
    '    let _ = std::fs::write(path, &text);',
    '    let _ = File::open(path);',
    '    let _ = std::fs::File::create(path);',
    '    let _ = path.read_dir();',
    '    if path.exists() && path.is_file() && !path.is_dir() {}',
    '    let _ = path.metadata();',
    '    let _ = path.canonicalize();',
    '    text',
    '}',
  ].join('\n');
  assert.deepEqual(lines(measureSource(source).fs), [3, 4, 5, 6, 7, 8, 8, 8, 9, 10]);
});

test('code in comments, string literals and #[cfg(test)] items is not production code', () => {
  const source = [
    '// fs::read(path) in a line comment',
    '/* path.exists() in a block /* nested */ comment */',
    '/// fs::write(path) in a doc comment',
    'const HELP: &str = "fs::read(path)";',
    'const RAW: &str = r#"File::open(path) and "quotes""#;',
    "const QUOTE: char = '\"';",
    "fn lifetime<'a>(path: &'a Path) -> bool { path.exists() }",
    "fn quote(c: char) -> bool { matches!(c, '\\''|'\"'|'\\\"') && \"fs::read(path)\".is_empty() }",
    '#[cfg(test)]',
    'fn helper(path: &Path) { fs::remove_file(path).unwrap() }',
    '#[cfg(test)]',
    '#[allow(clippy::unwrap_used)]',
    'mod tests {',
    '    fn make(dir: &Path) { let _ = std::fs::create_dir(dir); if dir.is_dir() { "}" ; } }',
    '}',
    'fn after(path: &Path) -> bool { path.is_file() }',
  ].join('\n');
  assert.deepEqual(lines(measureSource(source).fs), [7, 16]);
});

test('a #[cfg(test)] on a field, a generic item, or inside an item already under #[cfg(test)], hides only what it is written on', () => {
  const source = [
    'pub struct Row {',
    '    #[cfg(test)]',
    '    pub seen: HashMap<String, u8>,',
    '    pub file: String,',
    '    #[cfg(test)]',
    '    pub fixture_path: String',
    '}',
    '#[cfg(test)]',
    'pub fn helper<A, B>(path: &Path) -> bool { path.exists() }',
    'pub fn load(path: &Path) -> bool { path.exists() }',
    '#[cfg(test)]',
    'mod tests {',
    '    #[cfg(test)]',
    '    fn redundant() {}',
    '}',
    'pub fn after(path: &Path) -> bool { path.is_file() }',
  ].join('\n');
  const { fs, pub, pathFields } = measureSource(source);
  assert.deepEqual(lines(fs), [10, 16]);
  assert.deepEqual(lines(pub), [1, 10, 16]);
  assert.deepEqual(pathFields.map(({ line, text }) => [line, text]), [[4, 'file']]);
});

test('a file uses oxc when its code names an oxc_ crate in a use or a path', () => {
  const uses = (source) => lines(measureSource(source).oxc);
  assert.deepEqual(uses('use oxc_ast::ast::Program;\nfn f() {}'), [1]);
  assert.deepEqual(uses('use {\n    oxc_span::Span,\n};'), [2]);
  assert.deepEqual(uses('fn f(span: oxc_span :: Span) {}'), [1]);
  assert.deepEqual(uses('use oxc_allocator;'), [1]);
  assert.deepEqual(uses('// oxc_ast::Program\nconst NAME: &str = "oxc_parser::Parser";\nlet oxc_ready = true;'), []);
  assert.deepEqual(uses('#[cfg(test)]\nmod tests {\n    use oxc_parser::Parser;\n}'), []);
});

test('a public item is written pub; an item written pub(crate), pub(super) or pub(in path) is restricted', () => {
  const source = [
    'pub mod walk;',
    'pub use walk::Walk;',
    'pub struct Model {',
    '    pub files: Vec<String>,',
    '    pub(crate) count: usize,',
    '}',
    'pub(crate) enum Kind { A }',
    'impl Model {',
    '    pub const fn new() -> Self { todo!() }',
    '    pub(super) async fn load(&self) {}',
    '    pub unsafe extern "C" fn raw() {}',
    '}',
    'pub trait Rule {}',
    'pub type Rows = Vec<Model>;',
    'pub const LIMIT: usize = 1;',
    'pub(in crate::walk) static SEEN: usize = 0;',
    'fn private() {}',
    '#[cfg(test)]',
    'mod tests { pub fn helper() {} pub(crate) fn other() {} }',
  ].join('\n');
  const { pub, restricted } = measureSource(source);
  assert.deepEqual(lines(pub), [1, 2, 3, 9, 11, 13, 14, 15]);
  assert.deepEqual(pub.map((site) => site.text).slice(0, 5), ['pub mod walk', 'pub use walk', 'pub struct Model', 'pub const fn new', 'pub unsafe extern "C" fn raw']);
  assert.deepEqual(lines(restricted), [7, 10, 16]);
});

test('a rule name is what a rule returns from fn name, and a string literal equal to one is counted', () => {
  const rule = [
    'impl Rule for WeakAssertion {',
    "    fn name(&self) -> &'static str {",
    '        "weak-assertion"',
    '    }',
    '    fn family(&self) -> Family { Family::Audit }',
    '}',
    'impl Rule for DeadSkip { fn name(&self) -> &\'static str { "dead-skip" } }',
  ].join('\n');
  assert.deepEqual(ruleNames(rule), ['weak-assertion', 'dead-skip']);
  const source = [
    'const FIRST: &str = "weak-assertion";',
    'let other = ["dead-skip", "dead-skip-more", r"weak-assertion"];',
    '// "weak-assertion" in a comment',
    'let help = "see weak-assertion";',
    '#[cfg(test)]',
    'mod tests { const NAME: &str = "dead-skip"; }',
  ].join('\n');
  assert.deepEqual(lines(measureSource(source, ruleNames(rule)).ruleNames), [1, 2, 2]);
});

test('a public String path field is pub, a String, Option<String> or Vec<String>, and named for a file, path, dir or root', () => {
  const source = [
    'pub struct Row {',
    '    pub file: String,',
    '    pub test_files: Vec<String>,',
    '    pub config_path: Option<String>,',
    '    #[serde(default)]',
    '    pub collection_roots: Vec< String >,',
    '    pub dir: String }',
    'pub struct Other {',
    '    pub title_path: Vec<String>,',
    '    pub suite_path: Vec<String>,',
    '    pub profile: String,',
    '    pub filename: String,',
    '    pub root: PathBuf,',
    '    pub path: Option<PathBuf>,',
    '    pub(crate) file: String,',
    '    file_path: String,',
    '}',
    '#[cfg(test)]',
    'mod tests { pub struct Fixture { pub path: String } }',
  ].join('\n');
  assert.deepEqual(measureSource(source).pathFields.map(({ line, text }) => [line, text]), [
    [2, 'file'], [3, 'test_files'], [4, 'config_path'], [6, 'collection_roots'], [7, 'dir'],
  ]);
});

test('a thread_local! in production code is counted', () => {
  const source = [
    'thread_local! {',
    '    static TABLE: RefCell<Option<Table>> = const { RefCell::new(None) };',
    '}',
    'std::thread_local!(static OTHER: u8 = 0);',
    '// thread_local! in a comment',
    '#[cfg(test)]',
    'mod tests { thread_local!(static SEEN: u8 = 0); }',
  ].join('\n');
  assert.deepEqual(lines(measureSource(source).threadLocals), [1, 4]);
});

const script = fileURLToPath(new URL('./structure.mjs', import.meta.url));

// Calls `use` with the root of a workspace written for the test: a path and its content per file.
function scratch(files, use) {
  const root = mkdtempSync(join(tmpdir(), 'spirolo-structure-'));
  try {
    const all = { 'Cargo.toml': '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n', ...files };
    for (const [file, content] of Object.entries(all)) {
      mkdirSync(dirname(join(root, file)), { recursive: true });
      writeFileSync(join(root, file), content);
    }
    return use(root);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

const workspace = (files) => scratch(files, measureWorkspace);

const manifest = (name, dependencies = '') => `[package]\nname = "${name}"\nversion = "0.0.0"\nedition = "2021"\n${dependencies}`;
const rules = {
  'crates/spirolo-rules/Cargo.toml': manifest('spirolo-rules'),
  'crates/spirolo-rules/src/lib.rs': 'struct DeadSkip;\nimpl Rule for DeadSkip { fn name(&self) -> &\'static str { "dead-skip" } }\n',
};

test('the production code of a crate is its src/ files, without tests/ and without a file a #[cfg(test)] mod declares, whatever its visibility and other attributes', () => {
  const { crates, sourceFiles } = workspace({
    ...rules,
    'crates/spirolo-model/Cargo.toml': manifest('spirolo-model'),
    'crates/spirolo-model/src/lib.rs': 'pub mod load;\n#[cfg(test)]\nmod support;\n#[cfg(test)]\n#[allow(dead_code)]\npub(crate) mod fixtures;\n',
    'crates/spirolo-model/src/fixtures.rs': 'pub fn fixture() { std::fs::read("b").unwrap(); }\n',
    'crates/spirolo-model/src/load.rs': 'pub fn load(path: &Path) -> String {\n    std::fs::read_to_string(path).unwrap()\n}\n',
    'crates/spirolo-model/src/support.rs': 'pub fn fixture() { std::fs::read("a").unwrap(); }\n',
    'crates/spirolo-model/src/support/deep.rs': 'pub fn deeper() { std::fs::read("a").unwrap(); }\n',
    'crates/spirolo-model/tests/load.rs': '#[test]\nfn reads() { std::fs::read("a").unwrap(); }\n',
  });
  assert.deepEqual(crates['spirolo-model'].fsCalls, { count: 1, by: { 'crates/spirolo-model/src/load.rs': 1 } });
  assert.equal(sourceFiles['spirolo-model'], 2);
  assert.deepEqual(crates['spirolo-rules'].fsCalls, { count: 0, by: {} });
});

test('a crate sums the numbers of its files, and counts a file that uses oxc once', () => {
  const { crates } = workspace({
    ...rules,
    'crates/spirolo-model/Cargo.toml': manifest('spirolo-model'),
    'crates/spirolo-model/src/lib.rs': 'pub mod parse;\npub(crate) mod walk;\npub struct Row {\n    pub file: String,\n}\n',
    'crates/spirolo-model/src/parse.rs': 'use oxc_ast::Program;\nuse oxc_span::Span;\npub fn parse() {}\n',
    'crates/spirolo-model/src/walk.rs': 'thread_local!(static SEEN: u8 = 0);\npub(crate) fn walk() {}\n',
  });
  const { oxcFiles, publicItems, restrictedItems, stringPathFields, threadLocals } = crates['spirolo-model'];
  assert.deepEqual(oxcFiles, { count: 1, by: { 'crates/spirolo-model/src/parse.rs': 1 } });
  assert.deepEqual(publicItems, { count: 3, by: { 'crates/spirolo-model/src/lib.rs': 2, 'crates/spirolo-model/src/parse.rs': 1 } });
  assert.deepEqual(restrictedItems, { count: 2, by: { 'crates/spirolo-model/src/lib.rs': 1, 'crates/spirolo-model/src/walk.rs': 1 } });
  assert.deepEqual(stringPathFields, { count: 1, by: { 'crates/spirolo-model/src/lib.rs': 1 } });
  assert.deepEqual(threadLocals, { count: 1, by: { 'crates/spirolo-model/src/walk.rs': 1 } });
});

test('an external normal dependency is one cargo metadata lists as normal and not from the workspace', () => {
  const { crates } = workspace({
    ...rules,
    'crates/spirolo-model/Cargo.toml': manifest('spirolo-model', [
      '[dependencies]',
      'spirolo-rules = { path = "../spirolo-rules" }',
      'serde = "1"',
      'regex = { version = "1", optional = true }',
      "[target.'cfg(unix)'.dependencies]",
      'libc = "0.2"',
      'serde = { version = "1", features = ["std"] }',
      '[dev-dependencies]',
      'insta = "1"',
      '[build-dependencies]',
      'cc = "1"',
      '',
    ].join('\n')),
    'crates/spirolo-model/src/lib.rs': '',
  });
  assert.deepEqual(crates['spirolo-model'].externalDependencies, { count: 3, by: { libc: 1, regex: 1, serde: 1 } });
  assert.deepEqual(crates['spirolo-rules'].externalDependencies, { count: 0, by: {} });
});

test('rule-name literals are counted outside spirolo-rules, and the binary counts the lines of its main.rs', () => {
  const { crates } = workspace({
    ...rules,
    'crates/spirolo-rules/src/status.rs': 'pub const DEFAULT: &str = "dead-skip";\n',
    'crates/spirolo/Cargo.toml': manifest('spirolo'),
    'crates/spirolo/src/main.rs': 'mod resolution;\nfn main() {\n    println!("{}", "dead-skip");\n}\n',
    'crates/spirolo/src/resolution.rs': 'pub const SKIP: &str = "dead-skip";\n',
    'crates/spirolo-report/Cargo.toml': manifest('spirolo-report'),
    'crates/spirolo-report/src/main.rs': 'fn main() {}\n',
  });
  assert.deepEqual(crates.spirolo.ruleNameLiterals, {
    count: 2, by: { 'crates/spirolo/src/main.rs': 1, 'crates/spirolo/src/resolution.rs': 1 },
  });
  assert.deepEqual(crates.spirolo.mainLines, { count: 4, by: { 'crates/spirolo/src/main.rs': 4 } });
  assert.equal(crates['spirolo-rules'].ruleNameLiterals, undefined);
  assert.equal(crates['spirolo-report'].mainLines, undefined);
});

test('a workspace whose spirolo-rules registers no rule is an error, not a count of zero', () => {
  assert.throws(() => workspace({
    'crates/spirolo-rules/Cargo.toml': manifest('spirolo-rules'),
    'crates/spirolo-rules/src/lib.rs': 'pub fn registry() {}\n',
  }), /no rule name found in crates\/spirolo-rules\/src/);
});

// A measurement of one crate whose source files hold the given filesystem call sites.
const measurement = (...sites) => ({
  crates: { 'spirolo-rules': { fsCalls: { count: sites.length, by: Object.fromEntries(sites.map(({ file }) => [file, sites.filter((site) => site.file === file).length])) } } },
  sites: { 'spirolo-rules': { fsCalls: sites } },
});
const status = { file: 'crates/spirolo-rules/src/status.rs', line: 12, text: 'fs::read_to_string(' };
const config = { file: 'crates/spirolo-rules/src/config.rs', line: 40, text: '.exists(' };

test('a number that rose fails with its crate, the number, and the sites in each file whose count rose', () => {
  const baseline = measurement(config).crates;
  assert.deepEqual(compare(baseline, measurement(config, status)), [[
    'spirolo-rules: filesystem call sites rose from 1 to 2. The files whose count rose, and their sites:',
    '  crates/spirolo-rules/src/status.rs: 0 to 1',
    '    12: fs::read_to_string(',
    'If the rise is intended, write the baseline (node scripts/public/structure.mjs write) and say why in the pull request.',
  ].join('\n')]);
});

test('a number that fell, or a crate that is gone, fails and says to lower the baseline, so the gain is kept', () => {
  const baseline = measurement(config, status).crates;
  assert.deepEqual(compare(baseline, measurement(config)), [
    'spirolo-rules: filesystem call sites fell from 2 to 1: lower the baseline in this pull request, so the gain is kept: '
      + 'write the baseline (node scripts/public/structure.mjs write).',
  ]);
  assert.deepEqual(compare(baseline, measurement(status, config)), []);
  assert.deepEqual(compare({ 'spirolo-old': baseline['spirolo-rules'] }, { crates: {}, sites: {} }), [
    'spirolo-old: filesystem call sites fell from 2 to 0: lower the baseline in this pull request, so the gain is kept: '
      + 'write the baseline (node scripts/public/structure.mjs write).',
  ]);
});

test('a rise in a number without line sites names each dependency or file that rose', () => {
  const baseline = { spirolo: { externalDependencies: { count: 1, by: { clap: 1 } }, mainLines: { count: 4, by: { 'crates/spirolo/src/main.rs': 4 } } } };
  const now = { spirolo: { externalDependencies: { count: 2, by: { clap: 1, regex: 1 } }, mainLines: { count: 6, by: { 'crates/spirolo/src/main.rs': 6 } } } };
  const [dependencies, lines] = compare(baseline, { crates: now, sites: {} });
  assert.match(dependencies, /^spirolo: external normal dependencies rose from 1 to 2\. The files whose count rose, and their sites:\n {2}regex: 0 to 1\nIf/);
  assert.match(lines, /^spirolo: lines in src\/main\.rs rose from 4 to 6\. The files whose count rose, and their sites:\n {2}crates\/spirolo\/src\/main\.rs: 4 to 6\nIf/);
});

test('a filesystem call added to spirolo-rules fails against the baseline measured before it, naming its file and line', () => {
  const before = workspace(rules);
  const after = workspace({
    ...rules,
    'crates/spirolo-rules/src/lib.rs': `${rules['crates/spirolo-rules/src/lib.rs']}fn load() -> String {\n    std::fs::read_to_string("rules.json").unwrap()\n}\n`,
  });
  const [message, ...rest] = compare(before.crates, after);
  assert.deepEqual(rest, []);
  assert.match(message, /^spirolo-rules: filesystem call sites rose from 0 to 1\. The files whose count rose, and their sites:\n {2}crates\/spirolo-rules\/src\/lib\.rs: 0 to 1\n {4}4: fs::read_to_string\(\n/);
});

test('the command prints a row for every crate and lists each public String path field; write records the baseline, from any folder of the workspace', () => {
  const files = {
    ...rules,
    'crates/spirolo-model/Cargo.toml': manifest('spirolo-model', '[dependencies]\nserde = "1"\n'),
    'crates/spirolo-model/src/lib.rs': 'use oxc_span::Span;\npub struct Row {\n    pub file: String,\n}\n',
    'crates/spirolo-model/src/walk.rs': 'fn walk(path: &Path) -> bool { path.exists() }\n',
    'crates/spirolo/Cargo.toml': manifest('spirolo'),
    'crates/spirolo/src/main.rs': 'fn main() {\n    let _ = "dead-skip";\n}\n',
  };
  scratch(files, (root) => {
    const table = spawnSync(process.execPath, [script], { cwd: join(root, 'crates/spirolo-model'), encoding: 'utf8' });
    assert.equal(table.status, 0, table.stderr);
    assert.equal(table.stdout, [
      '| Crate | Filesystem call sites | Files that use oxc | External normal dependencies | Public items | Restricted items | Rule-name literals | Public String path fields | thread_local! | Lines in src/main.rs |',
      '| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |',
      '| spirolo | 0 | 0 of 1 | 0 | 0 | 0 | 1 | 0 | 0 | 3 |',
      '| spirolo-model | 1 | 1 of 2 | 1 | 1 | 0 | 0 | 1 | 0 | |',
      '| spirolo-rules | 0 | 0 of 1 | 0 | 0 | 0 | | 0 | 0 | |',
      '',
      'Public String path fields:',
      '  crates/spirolo-model/src/lib.rs:3: file',
      '',
    ].join('\n'));
    const write = spawnSync(process.execPath, [script, 'write'], { cwd: join(root, 'crates'), encoding: 'utf8' });
    assert.equal(write.status, 0, write.stderr);
    const baseline = JSON.parse(readFileSync(join(root, 'scripts/public/structure-baseline.json'), 'utf8'));
    assert.deepEqual(baseline, measureWorkspace(root).crates);
  });
});

test('the numbers of this workspace are the committed baseline', () => {
  const root = fileURLToPath(new URL('../..', import.meta.url));
  const messages = compare(JSON.parse(readFileSync(join(root, BASELINE), 'utf8')), measureWorkspace(root));
  if (messages.length) assert.fail(messages.join('\n\n'));
});
