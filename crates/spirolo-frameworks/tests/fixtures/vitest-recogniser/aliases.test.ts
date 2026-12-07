import { describe as group, expect, 'test' as check } from 'vitest';

group('a group', () => {
  check('a check', () => {
    expect(1).toBe(1);
  });
});
