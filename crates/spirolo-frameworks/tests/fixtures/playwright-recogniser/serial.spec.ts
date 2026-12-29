import { test } from '@playwright/test';

test.describe.serial('signup flow', () => {
  test('creates the account', async () => {
    throw new Error('the next step depends on this one');
  });

  test('confirms the email', async () => {});
});
