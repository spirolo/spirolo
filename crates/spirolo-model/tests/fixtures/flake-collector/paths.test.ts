import { copyFileSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { mkdtemp, readFile, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { expect, test } from 'vitest'

// A file URL under the temporary directory.
class ScratchUrl extends URL {
  constructor(name: string) {
    super(name, pathToFileURL(join(tmpdir(), '/')))
  }
}

test('a path added onto the temporary directory is private to the run', () => {
  const file = tmpdir() + '/added.txt'
  writeFileSync(file, 'a')
  expect(readFileSync(file, 'utf8')).toBe('a')
})

test('a temporary directory chosen by a condition is private to the run', () => {
  const dir = process.env.KEEP_OUTPUT ? tmpdir() : mkdtempSync(join(tmpdir(), 'chosen-'))
  writeFileSync(join(dir, 'chosen.txt'), 'b')
  expect(readFileSync(join(dir, 'chosen.txt'), 'utf8')).toBe('b')
})

test('an awaited temporary directory is private to the run', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'awaited-'))
  await writeFile(join(dir, 'awaited.txt'), 'c')
  expect(await readFile(join(dir, 'awaited.txt'), 'utf8')).toBe('c')
})

test('a file beside the test, by its folder or its URL, is the same every run', () => {
  const byFolder = readFileSync(join(import.meta.dirname, 'paths.test.ts'), 'utf8')
  const byUrl = readFileSync(new URL('./paths.test.ts', import.meta.url), 'utf8')
  expect(byUrl).toBe(byFolder)
})

test('a folder read off an object or a URL of another class is not known', () => {
  const options = { dir: import.meta.dirname }
  expect(readFileSync(join(options.dir, 'paths.test.ts'), 'utf8')).toContain('options.dir')
  writeFileSync(new ScratchUrl('scratch.txt'), 'd')
  expect(readFileSync(join(tmpdir(), 'scratch.txt'), 'utf8')).toBe('d')
})

test('a copy into the temporary directory reads its source and writes nothing outside', () => {
  const dir = mkdtempSync(join(tmpdir(), 'copy-'))
  copyFileSync(join(import.meta.dirname, 'paths.test.ts'), join(dir, 'copy.ts'))
  expect(readFileSync(join(dir, 'copy.ts'), 'utf8')).toContain('a copy into')
})
