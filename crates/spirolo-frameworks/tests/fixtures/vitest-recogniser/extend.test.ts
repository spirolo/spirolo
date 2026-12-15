import { describe, expect, test } from 'vitest';

const withUser = test.extend<{ user: string }>({
  user: async ({}, use) => {
    await use('ada');
  },
});

withUser('reads the file fixture', ({ user }) => {
  expect(user).toBe('ada');
});

describe('admin pages', () => {
  const withAdmin = test.extend<{ admin: boolean }>({
    admin: async ({}, use) => {
      await use(true);
    },
  });

  withAdmin('reads the suite fixture', ({ admin }) => {
    expect(admin).toBe(true);
  });
});
