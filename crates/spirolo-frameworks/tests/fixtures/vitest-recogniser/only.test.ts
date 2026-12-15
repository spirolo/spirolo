import { expect, test } from 'vitest';

test.only('focused', () => {
  expect(1).toBe(1);
});

test('left out', () => {
  expect(1).toBe(2);
});
