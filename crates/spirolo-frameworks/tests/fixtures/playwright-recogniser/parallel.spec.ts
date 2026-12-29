import { test } from '@playwright/test';

test.describe.parallel('search', () => {
  test.describe.configure({ retries: 1 });

  test('finds a page', async () => {});

  test('finds nothing', async () => {});
});
