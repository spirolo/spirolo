Spec files written for `tests/playwright.rs`, one idiom of the Playwright recogniser each.
What each test expects of a file (which tests exist, which are skipped and how, which tags
they carry) was compared with Playwright's own reading of it, in a copy of this folder:

```sh
npm install @playwright/test@1.65.2 zod@3.25.76 vitest@3.2.7
npx playwright test --list
npx playwright test --reporter=json <file>   # one file at a time: only.spec.ts focuses the run
npx vitest run vitest.spec.ts
```

No test asks for a browser fixture, so the run needs no browser. `vitest.spec.ts` is a
Vitest test, which Playwright refuses to load ("Vitest cannot be imported in a CommonJS
module"), so `playwright.config.ts` leaves it out.
