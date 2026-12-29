import { describe, expect, test } from 'vitest';

describe('written with function expressions', function () {
  test('reads its callback', function () {
    expect(1).toBe(1);
  });
});
