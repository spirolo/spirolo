import { defineConfig } from '@playwright/test';

// vitest.spec.ts is a Vitest test: Playwright refuses to load it.
export default defineConfig({ testDir: '.', testIgnore: 'vitest.spec.ts', workers: 1 });
