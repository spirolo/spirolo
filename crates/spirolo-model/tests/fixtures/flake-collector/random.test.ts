import { allFakers, faker } from '@faker-js/faker'
import { randomUUID } from 'node:crypto'
import { afterEach, expect, test, vi } from 'vitest'

afterEach(() => {
  vi.restoreAllMocks()
})

test('an imported randomUUID is a draw', () => {
  expect(randomUUID()).toHaveLength(36)
})

test('a faker reached through its locale table is a draw', () => {
  expect(allFakers['de'].person.firstName()).not.toBe('')
})

test('a seeded faker draw sits beside other method calls', () => {
  faker.seed(42)
  const names = [faker.person.firstName()]
  names.push('Ada')
  expect(names).toHaveLength(2)
})

test('the randomUUID of a test double is no draw, and a spy on it no crypto guard', () => {
  const ids = { randomUUID: () => 'first' }
  vi.spyOn(ids, 'randomUUID').mockReturnValue('second')
  expect(ids.randomUUID()).toBe('second')
})

test('a spy on the random of a test double is no Math.random guard', () => {
  const dice = { random: () => 4 }
  vi.spyOn(dice, 'random').mockReturnValue(6)
  expect(dice.random()).toBe(6)
})

test('the seed of another generator is no faker guard', () => {
  const generator = {
    state: 0,
    seed(value: number) {
      this.state = value
    },
  }
  generator.seed(7)
  expect(generator.state).toBe(7)
})

test('replacing Math.random is a guard, and setting a random property is not', () => {
  const original = Math.random
  Math.random = () => 0.5
  const settings = { random: 0 }
  settings.random = Math.random()
  Math.random = original
  expect(settings.random).toBe(0.5)
})

test('a randomUUID off globalThis.crypto is a draw, and one off a member of a double is not', () => {
  const doubles = { ids: { randomUUID: () => 'fixed' } }
  expect(globalThis.crypto.randomUUID()).not.toBe(doubles.ids.randomUUID())
})
