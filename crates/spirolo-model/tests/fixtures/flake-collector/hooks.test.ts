import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'

function total(values: number[]): number {
  return values.reduce((sum, value) => sum + value, 0)
}

const double = (value: number): number => value * 2

// Registers its hook in whichever suite calls it.
function useUtc(): void {
  beforeEach(() => {
    vi.stubEnv('TZ', 'UTC')
  })
}

afterEach(() => {
  vi.unstubAllEnvs()
})

describe('totals', () => {
  beforeEach(() => {
    vi.stubEnv('LANG', 'C')
  })
  useUtc()

  test('a total is read in the C locale and in UTC', () => {
    expect(total([1, double(2)])).toBe(5)
    expect(process.env.TZ).toBe('UTC')
    expect(process.env.LANG).toBe('C')
  })
})
