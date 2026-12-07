Spec files written for `tests/playwright.rs`, one idiom of the Playwright recogniser each.
What each test expects of a file (which tests exist, which are skipped and how, which tags
they carry) was compared with Playwright's own reading of it:

```sh
npm install @playwright/test@1.65.2 zod@3
npx playwright test --list
npx playwright test --reporter=json
```

No test asks for a browser fixture, so the run needs no browser.
