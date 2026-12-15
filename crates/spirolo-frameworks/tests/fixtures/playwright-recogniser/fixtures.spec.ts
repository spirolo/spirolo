import { test as base } from '@playwright/test';

const test = base.extend<{ user: string }>({
  user: async ({}, use) => {
    await use('ada');
  },
});

test('greets the user', async ({ user }) => {
  if (user !== 'ada') throw new Error(`unexpected user ${user}`);
});
