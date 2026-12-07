import { expect, it } from 'vitest';

function test(pattern: RegExp, value: string) {
  return pattern.test(value);
}

const describe = (value: string) => `slug ${value}`;

var suite = function (value: string) {
  return value.split('-');
};

const bench = ((value: string) => value.length) as (value: string) => number;

const valid = test(/^[a-z-]+$/, 'a-slug');
const label = describe('a-slug');
const words = suite('a-slug');
const size = bench('a-slug');

it('reads the module helpers', () => {
  expect(valid).toBe(true);
  expect(label).toBe('slug a-slug');
  expect(words).toEqual(['a', 'slug']);
  expect(size).toBe(6);
});
