import { expect, it } from 'vitest';
import describe from './describe-helper';
import * as test from './test-helper';

const label = describe('a-slug');
const valid = test.isSlug('a-slug');

it('reads the imported helpers', () => {
  expect(label).toBe('slug a-slug');
  expect(valid).toBe(true);
});
