import { expect, test } from 'vitest';

class Workflow {
  constructor(readonly name: string) {}
  run() {
    return `${this.name} ran`;
  }
}

function nightly() {
  const test = new Workflow('nightly');
  return test.run();
}

function isSlug(value: string) {
  function test(pattern: RegExp) {
    return pattern.test(value);
  }
  return test(/^[a-z-]+$/);
}

const matchesAll = (patterns: Array<(value: string) => boolean>, value: string) =>
  patterns.every((test) => test(value));

function longestName(suites: Record<string, unknown>) {
  let longest = 0;
  for (const test in suites) {
    longest = Math.max(longest, test.trim().length);
  }
  return longest;
}

test('runs a workflow', () => {
  expect(nightly()).toBe('nightly ran');
});

test('checks a slug', () => {
  expect(isSlug('a-slug')).toBe(true);
  expect(matchesAll([isSlug], 'a-slug')).toBe(true);
  expect(longestName({ checkout: 1, login: 2 })).toBe(8);
});
