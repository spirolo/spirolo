Test files written for `tests/flake_collector.rs`, one area of the flake collector each. Every
file passes under its runner, and type-checks, in a copy of this folder: the `.test.ts` files
under Vitest, `clock.spec.ts` under Playwright (in Chromium).

```sh
npm install vitest@4.1.12 @playwright/test@1.65.2 typescript@7.0.2 @types/node@22 @faker-js/faker@10.6.0
npx playwright install --only-shell chromium
npx vitest run --exclude clock.spec.ts
npx playwright test clock.spec.ts
npx tsc --noEmit --strict --module esnext --moduleResolution bundler --target es2022 --types node *.ts
```

`clock-forms.test.ts` measures a budget through each form a clock value takes on its way to
the assertion.

`calendar.test.ts` expects a calendar field of a fresh read, once typed through `String` and
once after the date was handed to the code under test.

`random.test.ts` draws from `node:crypto`, `globalThis.crypto` and `@faker-js/faker`, guards
the draws, and calls methods of the same names on test doubles that draw nothing.

`paths.test.ts` reads and writes files through paths built in each way the collector follows:
added onto, chosen between or awaited from a temporary directory, beside the test file, read
off an object, constructed by a `URL` subclass, and copied into a temporary directory.

`promises.test.ts` starts a dynamic import nobody waits for, and a load whose rejection a
`.catch` handles before its `.then`.

`restores.test.ts` installs doubles through `vi` and puts them back, calls methods of the
same names on an object that only records them, and stubs a captured original in under the
name of another global. `mocks.test.ts` mocks `node:fs` and `node:path` for the whole file, and
`node:crypto` inside one test. `clock.spec.ts` installs and fixes a page's clock.

`hooks.test.ts` stubs the environment in a suite's own hook; in a hook a declared function
registers, after a declared function and a function bound to a `const`; in hooks an arrow and a
function expression bound to a `const` register; in a module function a hook runs; and in a
function of the same name that a test declares.
