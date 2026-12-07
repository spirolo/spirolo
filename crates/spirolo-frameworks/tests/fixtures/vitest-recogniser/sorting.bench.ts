import { bench } from 'vitest';

bench('sorts a hundred numbers', () => {
  Array.from({ length: 100 }, (_, index) => (index * 7) % 100).sort((a, b) => a - b);
});
