import { test } from '@playwright/test';
import { z } from 'zod';

const person = z.object({ name: z.string() });
const user = person.extend({ email: z.string().email() });
const documented = user.describe('a person who can sign in');

test('parses a user', async () => {
  documented.parse({ name: 'ada', email: 'ada@example.com' });
});
