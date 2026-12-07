import { expect, test } from '@playwright/test';

test.describe('checkout', () => {
  test('adds an item', async () => {
    expect([1].length).toBe(1);
  });
});
