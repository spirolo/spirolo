// The structure baseline: numbers that say how far each workspace crate is from the
// architecture docs/architecture.md describes, measured on production code only (the crate's
// `src/` files, without items and modules under `#[cfg(test)]`, `tests/` or `benches/`).
//
//   node scripts/public/structure.mjs         print the numbers of every crate
//   node scripts/public/structure.mjs write   record them in scripts/public/structure-baseline.json
//
// structure.test.mjs fails when a crate's number differs from the recorded one: a rise names the
// sites in each file whose count rose, a fall asks for the baseline to be lowered so the gain is
// kept. The baseline also records each number per file (or per dependency) to locate a rise;
// a site that moves from one file to another changes no total and fails nothing.
// Comments and the contents of string literals are not code; the patterns below say what
// each number counts.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

// A call of a `std::fs` function, `File::open` or `File::create`, `read_dir`, or one of the
// `Path` methods that ask the disk.
const FS_CALL = /\bfs::[a-z_]+\s*\(|\bFile::(?:open|create)\s*\(|\bread_dir\s*\(|\.(?:exists|is_file|is_dir|metadata|canonicalize)\s*\(/g;

// An `oxc_` crate named in a `use` or a path.
const OXC = /\buse\s+(?:::)?oxc_\w+|\boxc_\w+\s*::/g;

// An item (not a field) written `pub`, and one written `pub(crate)`, `pub(super)` or
// `pub(in path)`. The string of `extern "C"` is already reduced to its quotes.
const ITEM = String.raw`\s+(?:(?:const|async|unsafe|extern(?:\s*"\s*")?)\s+)*(?:fn|struct|enum|union|trait|type|const|static|mod|use)\b(?:\s+(?:r#)?\w+)?`;
const PUB = new RegExp(String.raw`\bpub${ITEM}`, 'g');
const RESTRICTED = new RegExp(String.raw`\bpub\s*\(\s*(?:crate|super|in\s[^)]*)\)${ITEM}`, 'g');

// A field written `pub` whose type is `String`, `Option<String>` or `Vec<String>`.
const STRING_FIELD = /\bpub\s+(\w+)\s*:\s*(?:String|(?:Option|Vec)\s*<\s*String\s*>)\s*[,}]/g;

// Such a field holds a path when the last word of its name says so; `title_path` and
// `suite_path` hold test titles.
const holdsPath = (name) => {
  const words = name.split('_');
  return /^(?:file|path|dir|root)s?$/.test(words.at(-1)) && !words.some((word) => word === 'title' || word === 'suite');
};

// The line (from 1) of `offset` in `code`.
const lineAt = (code, offset) => code.slice(0, offset).split('\n').length;

// Each match of `pattern` in the production code, with its line and its text in the source.
function sites({ code, source }, pattern) {
  return [...code.matchAll(pattern)].map((match) => ({
    line: lineAt(code, match.index),
    text: source.slice(match.index, match.index + match[0].length),
  }));
}

// The string a rule returns from `fn name`: its body is that one literal.
const NAME_FN = /\bfn\s+name\s*\(\s*&\s*self\s*\)\s*->\s*&\s*'static\s+str\s*\{\s*"/g;

// The rule names registered in the given source of spirolo-rules, in source order.
export function ruleNames(source) {
  const { code, strings } = production(source);
  return [...code.matchAll(NAME_FN)].map((match) => {
    const quote = match.index + match[0].length - 1;
    return strings.find((string) => string.start === quote).value;
  });
}

const blank = (text) => text.replace(/[^\n]/g, ' ');
const isIdent = (char) => char !== undefined && /\w/.test(char);

// The source with comments blanked and string literals reduced to their quotes, so a pattern
// matches code only, every offset and line number unchanged; and the string literals' values.
function lex(source) {
  let code = '';
  const strings = [];
  let at = 0;
  while (at < source.length) {
    const rest = source.slice(at);
    let match;
    if (rest.startsWith('//')) {
      const end = source.indexOf('\n', at);
      const stop = end < 0 ? source.length : end;
      code += blank(source.slice(at, stop));
      at = stop;
    } else if (rest.startsWith('/*')) {
      let depth = 0;
      let end = at;
      do {
        if (source.startsWith('/*', end)) { depth += 1; end += 2; }
        else if (source.startsWith('*/', end)) { depth -= 1; end += 2; }
        else end += 1;
      } while (depth > 0 && end < source.length);
      code += blank(source.slice(at, end));
      at = end;
    } else if (!isIdent(source[at - 1]) && (match = /^[bc]?r(#*)"/.exec(rest))) {
      const close = `"${match[1]}`;
      const end = source.indexOf(close, at + match[0].length);
      const stop = end < 0 ? source.length : end;
      strings.push({ start: at, value: source.slice(at + match[0].length, stop) });
      code += match[0] + blank(source.slice(at + match[0].length, stop)) + close;
      at = stop + close.length;
    } else if (!isIdent(source[at - 1]) && (match = /^[bc]?"/.exec(rest))) {
      let end = at + match[0].length;
      while (end < source.length && source[end] !== '"') end += source[end] === '\\' ? 2 : 1;
      strings.push({ start: at, value: source.slice(at + match[0].length, end) });
      code += match[0] + blank(source.slice(at + match[0].length, end)) + '"';
      at = end + 1;
    } else if ((match = /^'(?:\\(?:u\{[\da-fA-F_]+\}|x[\da-fA-F]{2}|.)|[^\\'])'/u.exec(rest))) {
      code += `'${blank(match[0].slice(1, -1))}'`;
      at += match[0].length;
    } else {
      code += source[at];
      at += 1;
    }
  }
  return { code, strings };
}

// Past the bracket that closes the one at `open`.
function closing(code, open) {
  let depth = 0;
  for (let at = open; at < code.length; at += 1) {
    if ('([{'.includes(code[at])) depth += 1;
    else if (')]}'.includes(code[at]) && --depth === 0) return at + 1;
  }
  return code.length;
}

// The end of the item that starts at `from`: past the `;` that ends it, or past the `}` that
// closes its first block. An attribute on a field, a variant or a match arm ends at its `,`
// (one outside generic brackets) or before the bracket that closes the list it is in.
function itemEnd(code, from) {
  let depth = 0;
  let generics = 0;
  for (let at = from; at < code.length; at += 1) {
    const char = code[at];
    if ('([{'.includes(char)) depth += 1;
    else if (')]}'.includes(char)) {
      depth -= 1;
      if (depth < 0) return at;
      if (depth === 0 && char === '}') return at + 1;
    } else if (depth > 0) continue;
    else if (char === ';') return at + 1;
    else if (char === '<') generics += 1;
    else if (char === '>' && !'-='.includes(code[at - 1])) generics = Math.max(generics - 1, 0);
    else if (char === ',' && generics === 0) return at + 1;
  }
  return code.length;
}

// Production code: the lexed source with every item under `#[cfg(test)]` blanked, and the
// names of the modules such an item declares in another file (`#[cfg(test)] mod name;`).
function production(source) {
  let { code, strings } = lex(source);
  const testModules = [];
  for (const attribute of code.matchAll(/#\[\s*cfg\s*\(\s*test\s*\)\s*\]/g)) {
    // An attribute inside an item already blanked.
    if (code[attribute.index] !== '#') continue;
    let start = attribute.index + attribute[0].length;
    for (let next; (next = /^\s*#\[/.exec(code.slice(start)));) start = closing(code, start + next[0].length - 1);
    const end = itemEnd(code, start);
    const module = /^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;$/.exec(code.slice(start, end));
    if (module) testModules.push(module[1]);
    code = code.slice(0, attribute.index) + blank(code.slice(attribute.index, end)) + code.slice(end);
    strings = strings.filter((string) => string.start < attribute.index || string.start >= end);
  }
  return { code, strings, testModules };
}

// The sites each number counts in one source file, each with its line; `rules` are the
// registered rule names a string literal is compared with.
export function measureSource(source, rules = []) {
  const { code, strings } = production(source);
  const lexed = { code, source };
  return {
    fs: sites(lexed, FS_CALL),
    oxc: sites(lexed, OXC),
    pub: sites(lexed, PUB),
    restricted: sites(lexed, RESTRICTED),
    pathFields: [...code.matchAll(STRING_FIELD)].filter((match) => holdsPath(match[1]))
      .map((match) => ({ line: lineAt(code, match.index), text: match[1] })),
    threadLocals: sites(lexed, /\bthread_local\s*!/g),
    ruleNames: strings.filter((string) => rules.includes(string.value))
      .map((string) => ({ line: lineAt(code, string.start), text: `"${string.value}"` })),
  };
}

// The crate whose rules name themselves, and the binary whose entry point is measured.
const RULES_CRATE = 'spirolo-rules';
const BINARY = 'spirolo';

// Every `.rs` file under `dir`, sorted.
const rustFiles = (dir) => readdirSync(dir, { recursive: true, withFileTypes: true })
  .filter((entry) => entry.isFile() && entry.name.endsWith('.rs'))
  .map((entry) => join(entry.parentPath ?? entry.path, entry.name)).sort();

// The crate's production sources: its `src/` files, without the files of a module declared
// under `#[cfg(test)]`. Each with its path from the workspace root and its production code.
function productionFiles(root, src) {
  const sources = rustFiles(src).map((path) => ({ path, source: readFileSync(path, 'utf8') }));
  const testOnly = sources.flatMap(({ path, source }) => {
    const dir = ['main.rs', 'lib.rs', 'mod.rs'].includes(basename(path)) ? dirname(path) : path.slice(0, -'.rs'.length);
    return production(source).testModules.map((name) => join(dir, name));
  });
  return sources
    .filter(({ path }) => !testOnly.some((module) => path === `${module}.rs` || path.startsWith(`${module}/`)))
    .map(({ path, source }) => ({ file: relative(root, path).split('\\').join('/'), source }));
}

// A number's record: its total, and how much of it each file (or dependency) holds.
function record(keys) {
  const by = {};
  for (const key of keys) by[key] = (by[key] ?? 0) + 1;
  return { count: keys.length, by };
}

// The workspace that holds the folder `dir`: its root, the numbers of every crate by crate
// name, the sites behind each, and the count of production source files.
export function measureWorkspace(dir) {
  const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', '--offline'], {
    cwd: dir, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024,
  }));
  const root = metadata.workspace_root;
  const packages = [...metadata.packages].sort((a, b) => a.name.localeCompare(b.name));
  const src = (pkg) => join(dirname(pkg.manifest_path), 'src');
  const rulesCrate = packages.find((pkg) => pkg.name === RULES_CRATE);
  const names = rulesCrate ? productionFiles(root, src(rulesCrate)).flatMap(({ source }) => ruleNames(source)) : [];
  if (!names.length) throw new Error(`no rule name found in crates/${RULES_CRATE}/src: no \`fn name\` returns a string literal`);
  const crates = {};
  const sites = {};
  const sourceFiles = {};
  for (const pkg of packages) {
    const files = productionFiles(root, src(pkg));
    const measured = files.map(({ file, source }) => ({ file, numbers: measureSource(source, names) }));
    const perFile = (number) => measured.flatMap(({ file, numbers }) => numbers[number].map((site) => ({ file, ...site })));
    const lineSites = {
      fsCalls: perFile('fs'),
      oxcFiles: measured.filter(({ numbers }) => numbers.oxc.length).map(({ file, numbers }) => ({ file, ...numbers.oxc[0] })),
      publicItems: perFile('pub'),
      restrictedItems: perFile('restricted'),
      stringPathFields: perFile('pathFields'),
      threadLocals: perFile('threadLocals'),
      ...(pkg.name === RULES_CRATE ? {} : { ruleNameLiterals: perFile('ruleNames') }),
    };
    const numbers = {};
    for (const [number, list] of Object.entries(lineSites)) numbers[number] = record(list.map(({ file }) => file));
    numbers.externalDependencies = record([...new Set(pkg.dependencies
      .filter((dependency) => dependency.kind === null && !dependency.path).map((dependency) => dependency.name))].sort());
    if (pkg.name === BINARY) {
      const main = files.find(({ file }) => file.endsWith('/src/main.rs'));
      const lines = main.source.split('\n').length - 1;
      numbers.mainLines = { count: lines, by: { [main.file]: lines } };
    }
    crates[pkg.name] = numbers;
    sites[pkg.name] = lineSites;
    sourceFiles[pkg.name] = files.length;
  }
  return { root, crates, sites, sourceFiles };
}

// Each number: its key in the baseline, its name in a message, and its column in the table.
const NUMBERS = [
  ['fsCalls', 'filesystem call sites', 'Filesystem call sites'],
  ['oxcFiles', 'files that use oxc', 'Files that use oxc'],
  ['externalDependencies', 'external normal dependencies', 'External normal dependencies'],
  ['publicItems', 'public items', 'Public items'],
  ['restrictedItems', 'items restricted to the crate', 'Restricted items'],
  ['ruleNameLiterals', 'rule-name string literals', 'Rule-name literals'],
  ['stringPathFields', 'public String path fields', 'Public String path fields'],
  ['threadLocals', 'thread_local! in production code', 'thread_local!'],
  ['mainLines', 'lines in src/main.rs', 'Lines in src/main.rs'],
];

const WRITE = 'write the baseline (node scripts/public/structure.mjs write)';
const NONE = { count: 0, by: {} };

// One message per number that differs from the baseline, by crate then number.
export function compare(baseline, { crates, sites }) {
  const messages = [];
  for (const crate of Object.keys({ ...baseline, ...crates }).sort()) {
    for (const [number, label] of NUMBERS) {
      const was = baseline[crate]?.[number] ?? NONE;
      const now = crates[crate]?.[number] ?? NONE;
      if (now.count > was.count) {
        const rose = Object.keys(now.by).filter((key) => now.by[key] > (was.by[key] ?? 0));
        messages.push([
          `${crate}: ${label} rose from ${was.count} to ${now.count}. The files whose count rose, and their sites:`,
          ...rose.flatMap((key) => [
            `  ${key}: ${was.by[key] ?? 0} to ${now.by[key]}`,
            ...(sites[crate]?.[number] ?? []).filter((site) => site.file === key).map((site) => `    ${site.line}: ${site.text}`),
          ]),
          `If the rise is intended, ${WRITE} and say why in the pull request.`,
        ].join('\n'));
      } else if (now.count < was.count) {
        messages.push(`${crate}: ${label} fell from ${was.count} to ${now.count}: `
          + `lower the baseline in this pull request, so the gain is kept: ${WRITE}.`);
      }
    }
  }
  return messages;
}

// The recorded baseline, under the workspace root.
export const BASELINE = 'scripts/public/structure-baseline.json';

// The numbers as a Markdown table, one row per crate (a number a crate does not have is an
// empty cell), then each public String path field.
function table({ crates, sites, sourceFiles }) {
  const row = (cells) => `|${cells.map((cell) => (cell === '' ? ' ' : ` ${cell} `)).join('|')}|`;
  const cell = (crate, number) => {
    const measured = crates[crate][number];
    if (!measured) return '';
    return number === 'oxcFiles' ? `${measured.count} of ${sourceFiles[crate]}` : `${measured.count}`;
  };
  return [
    row(['Crate', ...NUMBERS.map(([, , title]) => title)]),
    row([':---', ...NUMBERS.map(() => '---:')]),
    ...Object.keys(crates).map((crate) => row([crate, ...NUMBERS.map(([number]) => cell(crate, number))])),
    '',
    'Public String path fields:',
    ...Object.values(sites).flatMap((crate) => crate.stringPathFields.map((site) => `  ${site.file}:${site.line}: ${site.text}`)),
    '',
  ].join('\n');
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [command] = process.argv.slice(2);
  const measured = measureWorkspace(process.cwd());
  if (command === 'write') {
    const baseline = join(measured.root, BASELINE);
    mkdirSync(dirname(baseline), { recursive: true });
    writeFileSync(baseline, `${JSON.stringify(measured.crates, null, 2)}\n`);
  } else if (command === undefined) {
    process.stdout.write(table(measured));
  } else {
    console.error(`unknown command ${command}: run with no argument to print the numbers, or with write to record the baseline`);
    process.exitCode = 1;
  }
}
