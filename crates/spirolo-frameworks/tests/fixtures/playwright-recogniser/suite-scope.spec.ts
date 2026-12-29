import { test } from '@playwright/test';

test.describe('admin', () => {
  test.skip(true, 'needs an admin account');

  test.beforeEach(async () => {});

  test('lists users', async () => {});
});

test('opens the home page', async () => {});
