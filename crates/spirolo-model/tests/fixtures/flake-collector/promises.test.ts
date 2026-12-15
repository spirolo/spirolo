import { expect, test, vi } from 'vitest'

const rendered: string[] = []

async function load(): Promise<string> {
  throw new Error('offline')
}

function render(value: string): void {
  rendered.push(value)
}

test('a dynamic import nobody waits for is dropped', () => {
  import('node:os')
  expect(rendered).toEqual([])
})

test('a load whose rejection is handled before its then is not dropped', async () => {
  load()
    .catch(() => 'cached')
    .then(render)
  await vi.waitFor(() => expect(rendered).toEqual(['cached']))
})
