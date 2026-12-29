import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { expect, test, vi } from 'vitest'

vi.mock('node:fs')
vi.mock('node:path')

test('the file system and the path module are mocked', () => {
  expect(vi.isMockFunction(readFileSync)).toBe(true)
  expect(vi.isMockFunction(join)).toBe(true)
})

test('a module mocked inside a test is mocked for the import after it', async () => {
  vi.doMock('node:crypto')
  const { randomUUID } = await import('node:crypto')
  expect(vi.isMockFunction(randomUUID)).toBe(true)
})
