Test files written for `tests/vitest.rs`, one idiom of the Vitest/Jest recogniser each. What
each test expects of a file (which cases and suites exist, which are skipped or run and how,
which carry fixtures) was compared with Vitest's own run of it, in a copy of this folder:

```sh
npm install vitest@4.1.12 @playwright/test@1.65.2
npx vitest run --reporter=json --outputFile=run.json
npx vitest bench --run --outputJson=bench.json
npx playwright test --list playwright.spec.ts
```

`modifiers.test.ts` passes only when its suite runs concurrently and its sequential case runs
after the others: its first case waits for the second, and the third expects both to have
finished. `describe-helper.ts` and `test-helper.ts` are the modules `imported-helpers.test.ts`
imports. `playwright.spec.ts` is a Playwright test, which Vitest refuses to run
("Playwright Test did not expect test.describe() to be called here"); Playwright lists it.
