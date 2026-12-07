import { expect, test } from 'vitest';

test.skip('not run', () => {
  expect(1).toBe(2);
});

test.todo('written later');

test.skipIf(process.platform !== 'win32')('skipped off windows', () => {
  expect(process.platform).toBe('win32');
});
