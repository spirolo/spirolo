import { afterEach, expect, test, vi } from 'vitest'

const originalFetch = globalThis.fetch

// Records the name of each call it receives, and installs or puts back nothing.
const recorder = {
  calls: [] as string[],
  timers: {
    install(): void {
      recorder.calls.push('install')
    },
    setFixedTime(time: number): void {
      recorder.calls.push(`setFixedTime ${time}`)
    },
  },
  restoreAllMocks(): void {
    this.calls.push('restoreAllMocks')
  },
  unstubAllGlobals(): void {
    this.calls.push('unstubAllGlobals')
  },
  unstubAllEnvs(): void {
    this.calls.push('unstubAllEnvs')
  },
  useRealTimers(): void {
    this.calls.push('useRealTimers')
  },
  setSystemTime(time: number): void {
    this.calls.push(`setSystemTime ${time}`)
  },
  spyOn(target: object, method: string): void {
    this.calls.push(`spyOn ${method}`)
  },
  stubGlobal(name: string): void {
    this.calls.push(`stubGlobal ${name}`)
  },
  mock(specifier: string): void {
    this.calls.push(`mock ${specifier}`)
  },
}

afterEach(() => {
  vi.stubGlobal('fetch', originalFetch)
  vi.unstubAllEnvs()
})

test('a stubbed fetch and a stubbed time zone name what they replace', async () => {
  vi.stubGlobal('fetch', async () => new Response('stubbed'))
  vi.stubEnv('TZ', 'UTC')
  const response = await fetch('https://example.com')
  expect(await response.text()).toBe('stubbed')
  expect(process.env.TZ).toBe('UTC')
})

test('the runner puts back what it installed', () => {
  const clock = { now: () => 1 }
  const spy = vi.spyOn(clock, 'now').mockReturnValue(2)
  expect(clock.now()).toBe(2)
  spy.mockRestore()
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2024-02-02'))
  vi.useRealTimers()
  vi.stubGlobal('crypto', { randomUUID: () => 'fixed' })
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  expect(clock.now()).toBe(1)
})

test('a call that shares a runner method name on another object guards nothing', () => {
  recorder.restoreAllMocks()
  recorder.unstubAllGlobals()
  recorder.unstubAllEnvs()
  recorder.useRealTimers()
  recorder.setSystemTime(0)
  recorder.spyOn(Math, 'random')
  recorder.stubGlobal('crypto')
  recorder.mock('node:crypto')
  recorder.timers.install()
  recorder.timers.setFixedTime(0)
  expect(recorder.calls).toHaveLength(10)
})

test('an original stubbed in under the name of another global installs a stub', () => {
  vi.stubGlobal('Request', originalFetch)
  expect(globalThis.Request).toBe(originalFetch)
  vi.unstubAllGlobals()
})
