import { expect, test } from 'vitest'

function copyright(): string {
  return `© ${new Date().getFullYear()} Example`
}

const shown: string[] = []

function show(date: Date): void {
  shown.push(date.toDateString())
}

test('the copyright names this year', () => {
  const year = String(new Date().getFullYear())
  expect(copyright()).toContain(year)
})

test('a date shown after an assertion is the one the test expects', () => {
  expect(shown).toEqual([])
  const today = new Date()
  show(today)
  expect(shown[0]).toBe(today.toDateString())
})
