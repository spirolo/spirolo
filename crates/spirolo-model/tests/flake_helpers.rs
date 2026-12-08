//! Flake extraction on snippets written for the helpers the extraction leans on: the imports
//! it reads, the waits and async functions it recognises, the values a test double returns
//! after a wait, the paths and hooks of a call, and the clock reads and assertions it follows.
//!
//! Each snippet is a Vitest test file (Vitest 4.1.12) or, for a Playwright page, a test file
//! that type-checks against `@playwright/test`.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use spirolo_model::{BuildOptions, FlakeGuard, FlakeKind, FlakeSite, Hook, Model};

/// The flake sites and guards of a project holding one test file, `source`.
fn facts(name: &str, source: &str) -> (Vec<FlakeSite>, Vec<FlakeGuard>) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("flake-helpers-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.test.ts"), source).unwrap();
    let model = Model::build(&root, &BuildOptions::default());
    (model.flake_sites, model.flake_guards)
}

/// The kind and line of each flake site of `source`, in span order.
fn sites(name: &str, source: &str) -> Vec<(FlakeKind, u32)> {
    facts(name, source)
        .0
        .iter()
        .map(|site| (site.kind, site.span.line))
        .collect()
}

#[test]
fn a_crypto_draw_imported_by_name_or_through_a_namespace_is_an_unseeded_random() {
    assert_eq!(
        sites(
            "crypto-imports",
            "import { randomUUID } from 'node:crypto'\n\
             import * as nodeCrypto from 'node:crypto'\n\
             import { expect, test } from 'vitest'\n\
             \n\
             test('two ids differ', () => {\n\
             \x20 const a = randomUUID()\n\
             \x20 const b = nodeCrypto.randomBytes(8).toString('hex')\n\
             \x20 expect(a).not.toBe(b)\n\
             })\n",
        ),
        [
            (FlakeKind::UnseededRandom, 6),
            (FlakeKind::UnseededRandom, 7)
        ]
    );
}

#[test]
fn a_crypto_call_that_draws_nothing_is_no_site() {
    assert_eq!(
        sites(
            "crypto-hash",
            "import { createHash } from 'node:crypto'\n\
             import * as nodeCrypto from 'node:crypto'\n\
             import { expect, test } from 'vitest'\n\
             \n\
             test('a digest is stable', () => {\n\
             \x20 const digest = createHash('sha256').update('a').digest('hex')\n\
             \x20 expect(digest).toBe(nodeCrypto.createHash('sha256').update('a').digest('hex'))\n\
             })\n",
        ),
        []
    );
}

#[test]
fn a_crypto_draw_imported_without_the_node_prefix_is_an_unseeded_random() {
    assert_eq!(
        sites(
            "crypto-unprefixed",
            "import { randomInt } from 'crypto'\n\
             import * as nodeCrypto from 'crypto'\n\
             import { expect, test } from 'vitest'\n\
             \n\
             test('two draws stay in range', () => {\n\
             \x20 const a = randomInt(10)\n\
             \x20 const b = nodeCrypto.randomInt(10)\n\
             \x20 expect(a + b).toBeLessThan(20)\n\
             })\n",
        ),
        [
            (FlakeKind::UnseededRandom, 6),
            (FlakeKind::UnseededRandom, 7)
        ]
    );
}

#[test]
fn only_the_set_timeout_of_timers_promises_is_a_fixed_wait() {
    assert_eq!(
        sites(
            "timers-promises",
            "import { setImmediate, setTimeout as sleep } from 'node:timers/promises'\n\
             import { expect, test } from 'vitest'\n\
             \n\
             test('waits', async () => {\n\
             \x20 await sleep(100)\n\
             \x20 expect(await setImmediate(42)).toBe(42)\n\
             })\n",
        ),
        [(FlakeKind::FixedTimeout, 5)]
    );
}

#[test]
fn the_set_timeout_of_timers_promises_without_the_node_prefix_is_a_fixed_wait() {
    assert_eq!(
        sites(
            "timers-promises-unprefixed",
            "import { setTimeout as sleep } from 'timers/promises'\n\
             import { test } from 'vitest'\n\
             \n\
             test('waits', async () => {\n\
             \x20 await sleep(100)\n\
             })\n",
        ),
        [(FlakeKind::FixedTimeout, 5)]
    );
}

#[test]
fn a_navigation_waits_for_networkidle_only_through_that_wait_until() {
    assert_eq!(
        sites(
            "wait-until",
            "import { test } from '@playwright/test'\n\
             \n\
             test('loads', async ({ page }) => {\n\
             \x20 await page.goto('/', { waitUntil: 'domcontentloaded' })\n\
             \x20 await page.goto('/', { waitUntil: 'networkidle' })\n\
             })\n",
        ),
        [(FlakeKind::Networkidle, 5)]
    );
}

#[test]
fn a_delay_is_literal_when_every_operand_of_its_arithmetic_is_a_number() {
    assert_eq!(
        sites(
            "literal-delays",
            "import { test } from '@playwright/test'\n\
             \n\
             test('settles', async ({ page }) => {\n\
             \x20 const base = Number(process.env.SLOW_MO ?? 0)\n\
             \x20 await page.waitForTimeout(2 * 1000)\n\
             \x20 await page.waitForTimeout(base * 2)\n\
             })\n",
        ),
        [(FlakeKind::FixedTimeout, 5)]
    );
}

#[test]
fn a_call_to_a_sleep_helper_of_the_file_is_a_fixed_wait_whatever_form_the_helper_takes() {
    assert_eq!(
        sites(
            "sleep-helpers",
            "import { setTimeout as sleep } from 'node:timers/promises'\n\
             import { test } from 'vitest'\n\
             \n\
             const pause = function (ms: number) {\n\
             \x20 return new Promise((resolve) => setTimeout(resolve, ms))\n\
             }\n\
             const nap = () => sleep(50)\n\
             async function settle() {\n\
             \x20 await sleep(50)\n\
             }\n\
             \n\
             test('waits', async () => {\n\
             \x20 await pause(100)\n\
             \x20 await nap()\n\
             \x20 await settle()\n\
             })\n",
        ),
        [
            (FlakeKind::FixedTimeout, 9),
            (FlakeKind::FixedTimeout, 13),
            (FlakeKind::FixedTimeout, 14),
            (FlakeKind::FixedTimeout, 15),
        ]
    );
}

#[test]
fn a_helper_whose_result_is_another_call_waits_on_no_timer() {
    assert_eq!(
        sites(
            "helper-calls",
            "import { expect, test } from 'vitest'\n\
             \n\
             async function reload(times: number) {\n\
             \x20 return times\n\
             }\n\
             const refresh = () => reload(1)\n\
             \n\
             test('reloads once', async () => {\n\
             \x20 expect(await refresh()).toBe(1)\n\
             })\n",
        ),
        []
    );
}

#[test]
fn a_dropped_call_is_unawaited_when_the_file_declares_its_callee_async() {
    assert_eq!(
        sites(
            "async-functions",
            "import { test } from 'vitest'\n\
             \n\
             function save() {}\n\
             const load = async () => {}\n\
             const store = async function () {}\n\
             export async function sync() {}\n\
             \n\
             test('drops', () => {\n\
             \x20 save()\n\
             \x20 load()\n\
             \x20 store()\n\
             \x20 sync()\n\
             })\n",
        ),
        [
            (FlakeKind::UnawaitedPromise, 10),
            (FlakeKind::UnawaitedPromise, 11),
            (FlakeKind::UnawaitedPromise, 12),
        ]
    );
}

#[test]
fn a_double_that_waits_then_returns_a_value_built_before_the_wait_adds_no_fixed_wait() {
    assert_eq!(
        sites(
            "built-results",
            "import { expect, test } from 'vitest'\n\
             \n\
             const user = { id: 1, name: 'Ada' }\n\
             const fixtures = { user }\n\
             \n\
             async function fetchUser() {\n\
             \x20 await new Promise((resolve) => setTimeout(resolve, 50))\n\
             \x20 return user\n\
             }\n\
             async function fetchName() {\n\
             \x20 await new Promise((resolve) => setTimeout(resolve, 50))\n\
             \x20 return fixtures.user.name\n\
             }\n\
             async function fetchLabel() {\n\
             \x20 await new Promise((resolve) => setTimeout(resolve, 50))\n\
             \x20 return `user-${user.id}`\n\
             }\n\
             async function fetchUsers() {\n\
             \x20 await new Promise((resolve) => setTimeout(resolve, 50))\n\
             \x20 return [user]\n\
             }\n\
             async function fetchPage() {\n\
             \x20 await new Promise((resolve) => setTimeout(resolve, 50))\n\
             \x20 return { items: [user], total: 1 }\n\
             }\n\
             \n\
             const api = { fetchUser, fetchName, fetchLabel, fetchUsers, fetchPage }\n\
             \n\
             test('fetches', async () => {\n\
             \x20 const results = await Promise.all(Object.values(api).map((get) => get()))\n\
             \x20 expect(results).toHaveLength(5)\n\
             })\n",
        ),
        []
    );
}

#[test]
fn a_wait_before_a_return_that_reads_state_is_a_fixed_wait() {
    assert_eq!(
        sites(
            "read-results",
            "import { expect, test } from 'vitest'\n\
             \n\
             const saved: string[] = []\n\
             \n\
             async function settled() {\n\
             \x20 await new Promise((resolve) => setTimeout(resolve, 50))\n\
             \x20 return saved.slice()\n\
             }\n\
             \n\
             test('saves', async () => {\n\
             \x20 saved.push('a')\n\
             \x20 const results = await Promise.all([settled()])\n\
             \x20 expect(results).toEqual([['a']])\n\
             })\n",
        ),
        [(FlakeKind::FixedTimeout, 6)]
    );
}

#[test]
fn a_filesystem_read_or_a_copy_into_a_temp_dir_writes_nothing_outside_it() {
    let (sites, _) = facts(
        "fs-access",
        "import * as fs from 'node:fs'\n\
         import { copyFileSync, readFileSync, writeFileSync } from 'node:fs'\n\
         import { tmpdir } from 'node:os'\n\
         import { join } from 'node:path'\n\
         import { expect, test } from 'vitest'\n\
         \n\
         test('copies the fixture', () => {\n\
         \x20 const out = join(tmpdir(), 'copy.ts')\n\
         \x20 writeFileSync(out, '')\n\
         \x20 copyFileSync(join(__dirname, 'a.test.ts'), out)\n\
         \x20 const read = readFileSync(join(__dirname, 'a.test.ts'), 'utf8')\n\
         \x20 expect(fs.existsSync(join(__dirname, 'a.test.ts'))).toBe(true)\n\
         \x20 expect(fs.readFileSync(out, 'utf8')).toBe(read)\n\
         })\n",
    );
    let io: Vec<_> = sites
        .iter()
        .filter(|site| site.kind == FlakeKind::RealIo)
        .map(|site| (site.span.line, site.writes))
        .collect();
    assert_eq!(io, [(10, false), (11, false), (12, false)]);
}

#[test]
fn a_site_in_a_hook_written_as_a_member_of_test_records_the_hook() {
    let (sites, _) = facts(
        "hooks",
        "import { test } from '@playwright/test'\n\
         \n\
         test.beforeEach(async ({ page }) => {\n\
         \x20 await page.waitForTimeout(500)\n\
         })\n\
         test.afterAll(async () => {\n\
         \x20 console.log(`run ${Math.random()} done`)\n\
         })\n\
         \n\
         test('opens', async ({ page }) => {\n\
         \x20 await page.goto('/')\n\
         })\n",
    );
    let hooks: Vec<_> = sites
        .iter()
        .map(|site| (site.span.line, site.hook))
        .collect();
    assert_eq!(
        hooks,
        [(4, Some(Hook::BeforeEach)), (7, Some(Hook::AfterAll))]
    );
}

#[test]
fn a_stub_global_back_to_the_global_or_to_a_module_const_holding_it_puts_it_back() {
    let (sites, guards) = facts(
        "put-back",
        "import { afterEach, expect, test, vi } from 'vitest'\n\
         \n\
         const originalFetch = globalThis.fetch\n\
         let currentUrl = globalThis.URL\n\
         \n\
         afterEach(() => {\n\
         \x20 vi.stubGlobal('fetch', originalFetch)\n\
         \x20 vi.stubGlobal('URL', currentUrl)\n\
         \x20 vi.stubGlobal('performance', globalThis.performance)\n\
         })\n\
         \n\
         test('stubs fetch', () => {\n\
         \x20 vi.stubGlobal('fetch', vi.fn())\n\
         \x20 expect(fetch).not.toBe(originalFetch)\n\
         })\n",
    );
    let put_back: Vec<_> = guards
        .iter()
        .map(|guard| (guard.span.line, guard.target.as_deref()))
        .collect();
    assert_eq!(put_back, [(7, Some("fetch")), (9, Some("performance"))]);
    let installed: Vec<_> = sites
        .iter()
        .filter(|site| site.kind == FlakeKind::MissingRestore)
        .map(|site| site.span.line)
        .collect();
    // A `let` may hold something else by the time the hook runs.
    assert_eq!(installed, [8, 13]);
}

#[test]
fn a_stub_global_back_to_a_module_const_read_off_global_or_window_puts_it_back() {
    let (_, guards) = facts(
        "put-back-global-window",
        "// @vitest-environment jsdom\n\
         import { afterEach, expect, test, vi } from 'vitest'\n\
         \n\
         const originalFetch = global.fetch\n\
         const originalScrollTo = window.scrollTo\n\
         \n\
         afterEach(() => {\n\
         \x20 vi.stubGlobal('fetch', originalFetch)\n\
         \x20 vi.stubGlobal('scrollTo', originalScrollTo)\n\
         })\n\
         \n\
         test('stubs fetch and scrollTo', () => {\n\
         \x20 vi.stubGlobal('fetch', vi.fn())\n\
         \x20 vi.stubGlobal('scrollTo', vi.fn())\n\
         \x20 expect(fetch).not.toBe(originalFetch)\n\
         \x20 expect(window.scrollTo).not.toBe(originalScrollTo)\n\
         })\n",
    );
    let put_back: Vec<_> = guards
        .iter()
        .map(|guard| (guard.span.line, guard.target.as_deref()))
        .collect();
    assert_eq!(put_back, [(8, Some("fetch")), (9, Some("scrollTo"))]);
}

#[test]
fn fake_timers_of_another_library_than_the_runner_are_no_missing_restore() {
    assert_eq!(
        sites(
            "sinon-timers",
            "import sinon from 'sinon'\n\
             import { expect, test } from 'vitest'\n\
             \n\
             test('fires after a second', () => {\n\
             \x20 const clock = sinon.useFakeTimers()\n\
             \x20 let fired = false\n\
             \x20 setTimeout(() => {\n\
             \x20   fired = true\n\
             \x20 }, 1000)\n\
             \x20 clock.tick(1000)\n\
             \x20 expect(fired).toBe(true)\n\
             \x20 clock.restore()\n\
             })\n",
        ),
        []
    );
}

#[test]
fn hrtime_bigint_reads_the_clock_and_another_process_method_does_not() {
    let (sites, _) = facts(
        "hrtime-bigint",
        "import { expect, test } from 'vitest'\n\
         \n\
         test('allocates fast and small', () => {\n\
         \x20 const start = process.hrtime.bigint()\n\
         \x20 const before = process.memoryUsage.rss()\n\
         \x20 const buffer = Buffer.alloc(1024)\n\
         \x20 expect(process.hrtime.bigint() - start).toBeLessThan(1_000_000_000n)\n\
         \x20 expect(process.memoryUsage.rss() - before).toBeLessThan(64 * 1024 * 1024)\n\
         \x20 expect(buffer).toHaveLength(1024)\n\
         })\n",
    );
    let clocks: Vec<_> = sites
        .iter()
        .map(|site| (site.kind, site.span.line, site.what.as_str()))
        .collect();
    assert_eq!(
        clocks,
        [
            (FlakeKind::WallClock, 4, "process.hrtime.bigint()"),
            (FlakeKind::WallClock, 7, "process.hrtime.bigint()"),
        ]
    );
}

#[test]
fn an_assertion_through_a_computed_matcher_still_compares_two_clock_reads() {
    assert_eq!(
        sites(
            "computed-matcher",
            "import { expect, test } from 'vitest'\n\
             \n\
             test.each([['toBeLessThan', 100]] as const)('parses in time (%s)', (matcher, bound) => {\n\
             \x20 const start = Date.now()\n\
             \x20 JSON.parse('{}')\n\
             \x20 expect(Date.now() - start)[matcher](bound)\n\
             })\n",
        ),
        [(FlakeKind::WallClock, 4), (FlakeKind::WallClock, 6)]
    );
}

#[test]
fn a_site_written_over_several_lines_is_shown_by_its_first_line_and_an_ellipsis() {
    let (sites, _) = facts(
        "shortened",
        "import { test } from '@playwright/test'\n\
         \n\
         test('settles', async ({ page }) => {\n\
         \x20 await page.waitForTimeout(500)\n\
         \x20 await page.waitForTimeout(\n\
         \x20   1000,\n\
         \x20 )\n\
         })\n",
    );
    let shown: Vec<_> = sites.iter().map(|site| site.what.as_str()).collect();
    assert_eq!(shown, ["page.waitForTimeout(500)", "page.waitForTimeout(…"]);
}

#[test]
fn a_site_longer_than_sixty_characters_is_shown_by_its_first_sixty_and_an_ellipsis() {
    let (sites, _) = facts(
        "cut-at-sixty",
        "import { readFileSync } from 'node:fs'\n\
         import { join } from 'node:path'\n\
         import { expect, test } from 'vitest'\n\
         \n\
         test('reads itself', () => {\n\
         \x20 const source = readFileSync(join(__dirname, 'a.test.ts'), { encoding: 'utf8' })\n\
         \x20 expect(source).toContain('reads itself')\n\
         })\n",
    );
    let shown: Vec<_> = sites.iter().map(|site| site.what.as_str()).collect();
    assert_eq!(
        shown,
        ["readFileSync(join(__dirname, 'a.test.ts'), { encoding: 'utf8…"]
    );
}

#[test]
fn a_wait_in_a_for_bounded_only_by_its_counter_is_a_fixed_wait() {
    assert_eq!(
        sites(
            "counted-for",
            "import { expect, test } from 'vitest'\n\
             \n\
             test('retries three times', async () => {\n\
             \x20 const seen: number[] = []\n\
             \x20 for (let attempt = 0; attempt < 3; attempt++) {\n\
             \x20   seen.push(attempt)\n\
             \x20   await new Promise((resolve) => setTimeout(resolve, 100))\n\
             \x20 }\n\
             \x20 expect(seen).toEqual([0, 1, 2])\n\
             })\n",
        ),
        [(FlakeKind::FixedTimeout, 7)]
    );
}

#[test]
fn a_clock_comparison_joined_to_a_state_read_by_or_holds_the_wait_and_is_no_deadline() {
    // Polling stops only once the time is past too: the clock sets a minimum wait.
    assert_eq!(
        sites(
            "or-deadline",
            "import { expect, test } from 'vitest'\n\
             \n\
             test('settles for at least a second', async () => {\n\
             \x20 const queue = ['a']\n\
             \x20 const until = Date.now() + 1000\n\
             \x20 setTimeout(() => queue.pop(), 100)\n\
             \x20 while (queue.length > 0 || Date.now() < until) {\n\
             \x20   await new Promise((resolve) => setTimeout(resolve, 50))\n\
             \x20 }\n\
             \x20 expect(queue).toEqual([])\n\
             })\n",
        ),
        [(FlakeKind::WallClock, 5), (FlakeKind::WallClock, 7)]
    );
}
