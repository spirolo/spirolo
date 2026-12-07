import { describe, expect, test } from 'vitest';

test.fails('expected to fail', () => {
  expect(1 + 1).toBe(3);
});

test.runIf(process.platform === 'win32')('on windows only', () => {
  expect(process.platform).toBe('win32');
});

describe.concurrent('checkout', () => {
  let release = () => {};
  const released = new Promise<void>((resolve) => {
    release = resolve;
  });
  let finished = 0;

  test('waits for the next case', async () => {
    await released;
    finished += 1;
  });

  test('releases the case before it', () => {
    release();
    finished += 1;
  });

  test.sequential('runs once both are done', () => {
    expect(finished).toBe(2);
  });
});
