import { expect, test } from 'vitest'

function work(): number {
  let total = 0
  for (let step = 0; step < 1000; step += 1) total += step
  return total
}

test('a budget read through a unary plus', () => {
  const start = +new Date()
  work()
  expect(+new Date() - start).toBeLessThan(1000)
})

test('a budget read through an await', async () => {
  const start = Date.now()
  work()
  const end = await Date.now()
  expect(end - start).toBeLessThan(1000)
})

test('a budget read through a property of the elapsed time', () => {
  const start = Date.now()
  work()
  expect(String(Date.now() - start).length).toBeLessThan(4)
})

test('a budget read through an element of process.hrtime()', () => {
  const start = process.hrtime()
  work()
  expect(process.hrtime()[0] - start[0]).toBeLessThan(1)
})

test('a budget read through a fallback clock', () => {
  const options: { start?: number } = {}
  const start = options.start ?? Date.now()
  work()
  expect(Date.now() - start).toBeLessThan(1000)
})

test('a budget read through a choice of clock', () => {
  const start = performance.now()
  work()
  const end = typeof performance === 'undefined' ? Date.now() : performance.now()
  expect(end - start).toBeLessThan(1000)
})
