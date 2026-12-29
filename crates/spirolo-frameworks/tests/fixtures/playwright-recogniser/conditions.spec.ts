import { test } from '@playwright/test';

test('heavy', async () => {
  test.slow();
});

test('not on chromium', async ({ browserName }) => {
  test.skip(browserName === 'chromium', 'chromium has no such API');
});

test('known broken', async () => {
  test.fixme(true, `see the tracker`);
});

test('computed reason', async () => {
  test.skip(true, `skipped on ${process.platform}`);
});

test('skipped before it is marked', async () => {
  test.skip(true, 'not on this branch');
  test.fixme(true, 'never reached');
});
