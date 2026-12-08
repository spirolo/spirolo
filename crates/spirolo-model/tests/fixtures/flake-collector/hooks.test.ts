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

// Register their hooks in whichever suite calls them, bound to a `const`.
const useCLocale = (): void => {
  beforeEach(() => {
    vi.stubEnv('LC_ALL', 'C')
  })
}
const useNoColor = function (): void {
  beforeEach(() => {
    vi.stubEnv('NO_COLOR', '1')
  })
}

describe('plain output', () => {
  useCLocale()
  useNoColor()

  test('output is read in the C locale and without colour', () => {
    expect(process.env.LC_ALL).toBe('C')
    expect(process.env.NO_COLOR).toBe('1')
  })
})

function stubTimeZone(): void {
  vi.stubEnv('TZ', 'UTC')
}

beforeEach(stubTimeZone)

test('a function of a test named like a hook function is no hook', () => {
  function stubTimeZone(): void {
    vi.stubEnv('TZ', 'Europe/Zurich')
  }
  stubTimeZone()
  expect(process.env.TZ).toBe('Europe/Zurich')
})
