import { expect, test } from 'vitest';

const defaults = {
  retries: 0,
  extend(more: { retries: number }) {
    return { ...this, ...more, read: (key: 'retries') => more[key] };
  },
};

const ci = defaults.extend({ retries: 2 });
const retries = ci.read('retries');

test('reads the extended settings', () => {
  expect(retries).toBe(2);
});
