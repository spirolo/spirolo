Test files written for `tests/flake_collector.rs`, one area of the flake collector each. Every
file is a Vitest test file that passes, and type-checks, in a copy of this folder:

```sh
npm install vitest@4.1.12 typescript@7.0.2 @types/node@22 @faker-js/faker@10.6.0
npx vitest run
npx tsc --noEmit --strict --module esnext --moduleResolution bundler --target es2022 --types node *.ts
```

`clock-forms.test.ts` measures a budget through each form a clock value takes on its way to
the assertion.

`calendar.test.ts` expects a calendar field of a fresh read, once typed through `String` and
once after the date was handed to the code under test.

`random.test.ts` draws from `node:crypto` and `@faker-js/faker`, guards the draws, and calls
methods of the same names on test doubles that draw nothing.

`paths.test.ts` reads and writes files through paths built in each way the collector follows:
added onto, chosen between or awaited from a temporary directory, beside the test file, read
off an object, constructed by a `URL` subclass, and copied into a temporary directory.

`promises.test.ts` starts a dynamic import nobody waits for, and a load whose rejection a
`.catch` handles before its `.then`.
