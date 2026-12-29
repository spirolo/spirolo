import { test } from '@playwright/test';

test.describe('written as a function', function () {
  test('inside a function', async () => {});
});

if (!process.env.SKIP_SLOW) {
  test('inside a block', async () => {});
}

for (const page of ['home', 'about']) test(`opens ${page}`, async () => {});
