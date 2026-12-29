import { test } from '@playwright/test';

test.skip('skipped', async () => {});

test.fixme('broken', async () => {});

test.fail('failing', async () => {
  throw new Error('expected to fail');
});
