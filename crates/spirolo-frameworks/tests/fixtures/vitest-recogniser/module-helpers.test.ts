import { expect, it } from 'vitest';

function test(pattern: RegExp, value: string) {
  return pattern.test(value);
}

const describe = (value: string) => `slug ${value}`;

const valid = test(/^[a-z-]+$/, 'a-slug');
const label = describe('a-slug');

it('reads the module helpers', () => {
  expect(valid).toBe(true);
  expect(label).toBe('slug a-slug');
});
