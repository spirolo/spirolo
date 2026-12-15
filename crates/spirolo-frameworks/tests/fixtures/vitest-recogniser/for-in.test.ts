import { expect, test } from 'vitest';

const limits: Record<string, number> = { free: 1, team: 10 };

for (const plan in limits) {
  test(`allows the ${plan} plan`, () => {
    expect(limits[plan]).toBeGreaterThan(0);
  });
}
