import { expect, test } from 'vitest';

const fixtures = {
  mock(define: () => void) {
    define();
  },
};

fixtures.mock(() => {
  test('defined through a helper', () => {
    expect(1).toBe(1);
  });
});
