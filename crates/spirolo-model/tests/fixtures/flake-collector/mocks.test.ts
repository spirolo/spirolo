import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { expect, test, vi } from 'vitest'

vi.mock('node:fs')
vi.mock('node:path')

test('the file system and the path module are mocked', () => {
  expect(vi.isMockFunction(readFileSync)).toBe(true)
  expect(vi.isMockFunction(join)).toBe(true)
})
