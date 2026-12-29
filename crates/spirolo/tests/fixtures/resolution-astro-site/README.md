A small synthetic Astro project that reproduces a run checked before `npm ci`: its
`tsconfig.json` extends `astro/tsconfigs/strict`, which is not installed, so
Spirolo reads it without that base.

`project/` holds a `package.json` with the two dependencies the run reads (`astro`,
`vitest`), a `tsconfig.json`, a `vitest.config.ts`, one module (`src/lib/glossary.ts`) and
one test that imports it (`tests/content/glossary-index.test.ts`). The module and the test
are written for this fixture. `installed/astro/` holds what the install puts under
`node_modules/astro/` that resolution reads: `tsconfigs/base.json` and
`tsconfigs/strict.json` verbatim from astro 6.3.8 (MIT), and its `package.json` cut to the
`tsconfigs` exports.

The test's relative import resolves with or without `installed/` copied to `node_modules/`, so
`check --all` reports the same findings either way. A test that needs a hole rewrites that
import to an alias the missing base would have to map.
