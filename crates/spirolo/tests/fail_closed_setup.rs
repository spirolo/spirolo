//! `spirolo check` end to end on `fail-closed-setup` fixtures: what a maintainer and an agent
//! get from the binary when a runner's setup does not fail closed.
//!
//! Seam 2 of the PRD's testing decisions. Four fixtures, each driven through the real binary
//! with `assert_cmd`, its findings JSON read back:
//!
//! - `all_present`: a Vitest config whose setup file fails closed on all four classes →
//!   nothing, the rule is `ok`.
//! - `each_removed`: the same setup with one invariant taken out at a time → one finding
//!   naming that invariant and the setup file.
//! - `no_msw`: a project with no mock server → only the two runner invariants are judged.
//! - `monorepo_preset`: three packages composing one preset that lacks an invariant → one
//!   finding at the preset with `packages: 3`.
//!
//! The rule's branches are covered on hand-built models in `spirolo-rules`; here we prove the
//! wiring — the setup-file analysis, the preset chain, the rule and the report — is whole.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use predicates::prelude::*;
use serde_json::Value;

#[path = "support/policy.rs"]
mod policy_support;

#[allow(dead_code)]
#[path = "support/status.rs"]
mod status_support;

#[path = "support/command.rs"]
mod command_support;
use command_support::spirolo;

/// A fresh project directory under the target tree, named after the test that asked for it.
fn project(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    policy_support::info(&path);
    path
}

/// Write `contents` to `path` under `root`, creating parents.
fn write(root: &Path, path: &str, contents: &str) {
    let full = root.join(path);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(full, contents).unwrap();
}

/// The `findings` array of `spirolo check --format json --rule fail-closed-setup` on `root`.
fn findings(root: &Path) -> Vec<Value> {
    let output = spirolo()
        .timeout(std::time::Duration::from_secs(10))
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--rule",
            "fail-closed-setup",
        ])
        .arg(root)
        .output()
        .unwrap();
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    json["findings"].as_array().cloned().unwrap_or_default()
}

/// A Vitest project whose setup file's four lines can each be dropped: `onUnhandledRequest`,
/// the console guard, the `afterEach(restoreAllMocks)`, and the `beforeAll(server.listen)`.
/// `restoreMocks` is left to the `afterEach` rather than the config so all four live in the
/// setup file, one per line. `drop` names the line to leave out, or `""` to keep them all.
fn strong_project(name: &str, drop: &str) -> PathBuf {
    let root = project(name);
    write(
        &root,
        "vitest.config.ts",
        "import { defineConfig } from 'vitest/config'\n\
         export default defineConfig({\n\
         \x20 test: { include: ['src/**/*.test.ts'], setupFiles: ['./src/setup.ts'] },\n\
         })\n",
    );
    // Build the setup file, leaving out the dropped invariant.
    let listen_options = if drop == "unhandled" {
        "server.listen()"
    } else {
        "server.listen({ onUnhandledRequest: 'error' })"
    };
    let mut setup = String::from("import { beforeAll, afterEach, vi } from 'vitest'\n");
    setup.push_str("import { setupServer } from 'msw/node'\n");
    setup.push_str("export const server = setupServer()\n");
    // The global-server invariant is the `listen()` sitting in a `beforeAll`; dropping it calls
    // `listen()` outside a hook so MSW is still present (the request invariants stay decidable)
    // while the global-server invariant is gone.
    let listen_line = if drop == "server" {
        format!("{listen_options}\n")
    } else {
        format!("beforeAll(() => {{ {listen_options} }})\n")
    };
    setup.push_str(&listen_line);
    if drop != "console" {
        setup.push_str(
            "vi.spyOn(console, 'error').mockImplementation(() => { throw new Error('no logs') })\n",
        );
    }
    if drop != "restore" {
        setup.push_str("afterEach(() => { vi.restoreAllMocks() })\n");
    }
    write(&root, "src/setup.ts", &setup);
    write(
        &root,
        "src/example.test.ts",
        "import { it, expect } from 'vitest'\n\
         it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    root
}

#[test]
fn a_setup_with_all_four_invariants_is_silent() {
    let root = strong_project("fcs-all", "");
    assert!(
        findings(&root).is_empty(),
        "a setup that fails closed on all four classes is not a finding: {:#?}",
        findings(&root)
    );
}

/// Assert that dropping `drop` yields exactly one finding whose invariant evidence is `slug`
/// and whose location is the setup file.
fn one_finding_for(drop: &str, slug: &str) {
    let root = strong_project(&format!("fcs-drop-{drop}"), drop);
    let found = findings(&root);
    assert_eq!(
        found.len(),
        1,
        "dropping {drop} leaves exactly one finding: {found:#?}"
    );
    let invariant = found[0]["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "invariant")
        .expect("an invariant evidence entry");
    assert_eq!(invariant["value"], slug, "{found:#?}");
    assert_eq!(
        found[0]["file"], "src/setup.ts",
        "the finding names the setup file: {found:#?}"
    );
    assert_eq!(found[0]["rule"], "fail-closed-setup");
}

#[test]
fn dropping_the_unhandled_request_error_reports_it() {
    one_finding_for("unhandled", "unhandled-request-error");
}

#[test]
fn dropping_the_console_guard_reports_it() {
    one_finding_for("console", "console-guard");
}

#[test]
fn dropping_the_restore_mocks_reports_it() {
    one_finding_for("restore", "restore-mocks");
}

#[test]
fn dropping_the_global_server_reports_it() {
    one_finding_for("server", "global-server");
}

#[test]
fn a_project_without_msw_reports_only_the_two_runner_invariants() {
    // No mock server anywhere: the setup file guards nothing. Only the console guard and the
    // mock reset are judged; the two MSW invariants are not applicable.
    let root = project("fcs-no-msw");
    write(
        &root,
        "vitest.config.ts",
        "import { defineConfig } from 'vitest/config'\n\
         export default defineConfig({\n\
         \x20 test: { include: ['src/**/*.test.ts'], setupFiles: ['./src/setup.ts'] },\n\
         })\n",
    );
    write(&root, "src/setup.ts", "export const nothing = true\n");
    write(
        &root,
        "src/example.test.ts",
        "import { it, expect } from 'vitest'\n\
         it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    let found = findings(&root);
    assert_eq!(
        found.len(),
        2,
        "without MSW only the console guard and mock reset are judged: {found:#?}"
    );
    let slugs: Vec<String> = found
        .iter()
        .map(|f| {
            f["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["key"] == "invariant")
                .unwrap()["value"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert!(slugs.contains(&"console-guard".to_owned()), "{slugs:?}");
    assert!(slugs.contains(&"restore-mocks".to_owned()), "{slugs:?}");
    assert!(
        !slugs.contains(&"unhandled-request-error".to_owned())
            && !slugs.contains(&"global-server".to_owned()),
        "the MSW invariants are not reported without a mock server: {slugs:?}"
    );
}

#[cfg(unix)]
#[test]
fn three_packages_composing_one_preset_report_once_at_the_preset() {
    // A monorepo where three packages each `mergeConfig` the same preset. The preset declares
    // the setup files (so the whole chain fails closed on the MSW invariants), but none of the
    // three configs sets `restoreMocks` and the shared setup has no `afterEach(restoreAllMocks)`
    // — so the mock-reset invariant is absent for all three, and the rule lifts it to the
    // preset with `packages: 3`.
    let root = project("fcs-monorepo");
    write(
        &root,
        "pnpm-workspace.yaml",
        "packages:\n  - 'packages/*'\n",
    );
    write(
        &root,
        "package.json",
        "{ \"name\": \"root\", \"private\": true }\n",
    );
    // The shared preset: setup files that fail closed on the MSW invariants and the console,
    // but no restoreMocks and no afterEach(restoreAllMocks).
    write(
        &root,
        "packages/config/package.json",
        "{ \"name\": \"@fixture/config\", \"version\": \"1.0.0\", \"main\": \"vitest.mjs\" }\n",
    );
    write(
        &root,
        "packages/config/vitest.mjs",
        "import { defineConfig } from 'vitest/config'\n\
         export default defineConfig({\n\
         \x20 test: { include: ['src/**/*.test.ts'], setupFiles: ['./setup.ts'] },\n\
         })\n",
    );
    write(
        &root,
        "packages/config/setup.ts",
        "import { beforeAll, vi } from 'vitest'\n\
         import { setupServer } from 'msw/node'\n\
         export const server = setupServer()\n\
         beforeAll(() => { server.listen({ onUnhandledRequest: 'error' }) })\n\
         vi.spyOn(console, 'error').mockImplementation(() => { throw new Error('no logs') })\n",
    );
    for pkg in ["a", "b", "c"] {
        write(
            &root,
            &format!("packages/{pkg}/package.json"),
            &format!(
                "{{ \"name\": \"@fixture/{pkg}\", \"version\": \"1.0.0\", \"dependencies\": {{ \"@fixture/config\": \"1.0.0\" }} }}\n"
            ),
        );
        write(
            &root,
            &format!("packages/{pkg}/vitest.config.mjs"),
            "import { defineConfig, mergeConfig } from 'vitest/config'\n\
             import preset from '@fixture/config'\n\
             export default mergeConfig(preset, defineConfig({ test: {} }))\n",
        );
        write(
            &root,
            &format!("packages/{pkg}/src/example.test.ts"),
            "import { it, expect } from 'vitest'\n\
             it('adds', () => { expect(1 + 1).toBe(2) })\n",
        );
    }
    // Symlink the preset into each package's node_modules so the resolver follows `@fixture/config`.
    for pkg in ["a", "b", "c"] {
        let link_dir = root.join(format!("packages/{pkg}/node_modules/@fixture"));
        std::fs::create_dir_all(&link_dir).unwrap();
        let target = root.join("packages/config");
        std::os::unix::fs::symlink(&target, link_dir.join("config")).unwrap();
    }

    let found = findings(&root);
    let restore: Vec<&Value> = found
        .iter()
        .filter(|f| {
            f["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["key"] == "invariant" && e["value"] == "restore-mocks")
        })
        .collect();
    assert_eq!(
        restore.len(),
        1,
        "one decision at the preset, not one per package: {found:#?}"
    );
    assert_eq!(
        restore[0]["file"], "packages/config/vitest.mjs",
        "the finding is located at the preset: {:#?}",
        restore[0]
    );
    let packages = restore[0]["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "packages")
        .expect("a packages evidence entry");
    assert_eq!(packages["value"], "3", "{:#?}", restore[0]);
}

#[test]
fn an_unreadable_config_is_one_could_not_decide_row_not_two_absences() {
    // A config whose preset does not resolve: the setup cannot be read, so the rule says so
    // once rather than reporting the console guard and mock reset as absent.
    let root = project("fcs-unread");
    write(
        &root,
        "vitest.config.ts",
        "import baseConfig from '@nowhere/config-vitest/base'\nexport default baseConfig\n",
    );
    write(
        &root,
        "src/example.test.ts",
        "import { it, expect } from 'vitest'\nit('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide");
    assert_eq!(found[0]["file"], "vitest.config.ts");
    assert!(
        found[0]["explain"]
            .as_str()
            .unwrap()
            .contains("preset '@nowhere/config-vitest/base' could not be resolved"),
        "{:#?}",
        found[0]
    );
}

#[test]
fn msw_presence_is_decided_per_gate_not_tree_wide() {
    // Two packages: `a` uses MSW (handlers under src/mocks, a setup that starts the server
    // without `onUnhandledRequest: 'error'`), `b` does not. The MSW invariants are judged for
    // `a` only; `b` is never told to configure a mock server another package uses.
    let root = project("fcs-per-gate-msw");
    write(
        &root,
        "pnpm-workspace.yaml",
        "packages:\n  - 'packages/*'\n",
    );
    write(
        &root,
        "package.json",
        "{ \"name\": \"root\", \"private\": true }\n",
    );
    for pkg in ["a", "b"] {
        write(
            &root,
            &format!("packages/{pkg}/package.json"),
            &format!("{{ \"name\": \"@fixture/{pkg}\", \"version\": \"1.0.0\" }}\n"),
        );
        write(
            &root,
            &format!("packages/{pkg}/vitest.config.ts"),
            "import { defineConfig } from 'vitest/config'\n\
             export default defineConfig({\n\
             \x20 test: { include: ['src/**/*.test.ts'], setupFiles: ['./src/setup.ts'], restoreMocks: true },\n\
             })\n",
        );
        write(
            &root,
            &format!("packages/{pkg}/src/example.test.ts"),
            "import { it, expect } from 'vitest'\n\
             it('adds', () => { expect(1 + 1).toBe(2) })\n",
        );
    }
    write(
        &root,
        "packages/a/src/mocks/handlers.ts",
        "import { http, HttpResponse } from 'msw'\n\
         export const handlers = [http.get('*/v1/users', () => HttpResponse.json({}))]\n",
    );
    write(
        &root,
        "packages/a/src/setup.ts",
        "import { beforeAll, vi } from 'vitest'\n\
         import { setupServer } from 'msw/node'\n\
         export const server = setupServer()\n\
         beforeAll(() => { server.listen() })\n\
         vi.spyOn(console, 'error').mockImplementation(() => { throw new Error('no logs') })\n",
    );
    write(
        &root,
        "packages/b/src/setup.ts",
        "import { vi } from 'vitest'\n\
         vi.spyOn(console, 'error').mockImplementation(() => { throw new Error('no logs') })\n",
    );

    let found = findings(&root);
    let files: Vec<(&str, &str)> = found
        .iter()
        .map(|f| {
            let invariant = f["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["key"] == "invariant")
                .map_or("", |e| e["value"].as_str().unwrap());
            (f["file"].as_str().unwrap(), invariant)
        })
        .collect();
    assert_eq!(
        files,
        vec![("packages/a/src/setup.ts", "unhandled-request-error")],
        "only a's own MSW gap, nothing for b: {found:#?}"
    );
}

#[test]
fn the_findings_json_is_stable() {
    let root = strong_project("fcs-snapshot", "console");
    insta::assert_json_snapshot!(
        "check_json_fail_closed_setup",
        status_support::redact_status(&serde_json::Value::Array(findings(&root)))
    );
}

#[test]
fn fail_closed_setup_runs_under_the_gate_family() {
    let root = strong_project("fcs-gate-family", "restore");
    // `spirolo gate` runs the gate family, which fail-closed-setup is in.
    spirolo()
        .args(["gate", "--all"])
        .arg(&root)
        .assert()
        .stdout(predicate::str::contains("fail-closed-setup"));
    // `spirolo audit` runs the audit family, which fail-closed-setup is not in.
    spirolo()
        .args(["audit", "--all"])
        .arg(&root)
        .assert()
        .stdout(predicate::str::contains("fail-closed-setup").not());
}

/// The invariant slugs of every finding on `root`, in report order.
fn invariants(root: &Path) -> Vec<String> {
    findings(root)
        .iter()
        .filter_map(|finding| {
            finding["evidence"]
                .as_array()?
                .iter()
                .find(|e| e["key"] == "invariant")
                .and_then(|e| e["value"].as_str())
                .map(str::to_owned)
        })
        .collect()
}

/// A Jest project whose `package.json` loads `src/setupTests.js` after the environment, with
/// that setup's source as given and one test beside it.
fn jest_setup_project(name: &str, setup: &str) -> PathBuf {
    let root = project(name);
    write(
        &root,
        "package.json",
        r#"{ "name": "x", "jest": { "setupFilesAfterEnv": ["<rootDir>/src/setupTests.js"] } }"#,
    );
    write(&root, "src/setupTests.js", setup);
    write(
        &root,
        "src/a.test.js",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    root
}

#[test]
fn a_console_method_assigned_a_throwing_function_is_a_guard() {
    // grommet's src/setupTests.js, verbatim (round 1 false row).
    let root = jest_setup_project(
        "fcs-assign-throw",
        "global.console.warn = (message) => {\n  throw message;\n};\n\
         global.console.error = (message) => {\n  throw message;\n};\n",
    );
    let found = invariants(&root);
    assert!(
        !found.contains(&"console-guard".to_owned()),
        "a console.error that throws is a guard: {found:?}"
    );
    assert!(found.contains(&"restore-mocks".to_owned()), "{found:?}");
}

#[test]
fn a_console_wrapper_that_forwards_or_silences_is_not_a_guard() {
    // mantine's jsdom.mocks.ts filter-and-forward, instantsearch's tests/utils/setupTests.ts
    // silencing assignment and ui-kitten's jest.setup.js silencing spies: none fails a test.
    let sources = [
        (
            "fcs-assign-forward",
            "const originalConsoleError = console.error;\n\
             console.error = (...data) => {\n\
             \x20 if (\n\
             \x20   typeof data[0]?.toString === 'function' &&\n\
             \x20   data[0].toString().includes('Error: Could not parse CSS stylesheet')\n\
             \x20 ) {\n\
             \x20   return;\n\
             \x20 }\n\
             \x20 originalConsoleError(...data);\n\
             };\n",
        ),
        (
            // mantine's shape with a filter string that names a throw: the word is no throw.
            "fcs-assign-forward-thrown",
            "const originalConsoleError = console.error;\n\
             console.error = (...data) => {\n\
             \x20 if (String(data[0]).includes('Error: Uncaught [Error: expected to be thrown]')) {\n\
             \x20   return;\n\
             \x20 }\n\
             \x20 originalConsoleError(...data);\n\
             };\n",
        ),
        (
            // react-devtools-shared's setupTests.js console.error, verbatim: it rethrows one
            // message and forwards every other to the original.
            "fcs-assign-forward-rethrow-one",
            "const originalConsoleError = console.error;\nconst consoleErrorMock = jest.fn();\nconst shouldIgnoreConsoleErrorOrWarn = () => false;\nconsole.error = (...args) => {\n  let firstArg = args[0];\n  if (typeof firstArg === 'string' && firstArg.startsWith('Warning: ')) {\n    // Older React versions might use the Warning: prefix. I'm not sure\n    // if they use this code path.\n    firstArg = firstArg.slice(9);\n  }\n  if (firstArg === 'React instrumentation encountered an error: %o') {\n    // Rethrow errors from React.\n    throw args[1];\n  } else if (\n    typeof firstArg === 'string' &&\n    (firstArg.startsWith(\"It looks like you're using the wrong act()\") ||\n      firstArg.startsWith(\n        'The current testing environment is not configured to support act',\n      ) ||\n      firstArg.startsWith('You seem to have overlapping act() calls') ||\n      firstArg.startsWith(\n        'ReactDOM.render is no longer supported in React 18.',\n      ))\n  ) {\n    // DevTools intentionally wraps updates with acts from both DOM and test-renderer,\n    // since test updates are expected to impact both renderers.\n    return;\n  } else if (shouldIgnoreConsoleErrorOrWarn(args)) {\n    // Allows testing how DevTools behaves when it encounters console.error without cluttering the test output.\n    // Errors can be ignored by running in a special context provided by utils.js#withErrorsOrWarningsIgnored\n    return;\n  }\n\n  consoleErrorMock(...args);\n  originalConsoleError.apply(console, args);\n};\n",
        ),
        (
            "fcs-assign-jest-fn",
            "global.console.info = jest.fn();\nglobal.console.warn = jest.fn();\n",
        ),
        (
            "fcs-spy-silence",
            "beforeAll(() => {\n\
             \x20 jest.spyOn(console, 'error').mockImplementation((msg) => {\n\
             \x20   if (typeof msg === 'string' && msg.includes('act(...)')) {\n\
             \x20     return;\n\
             \x20   }\n\
             \x20 });\n\
             });\n\
             afterAll(() => {\n  jest.restoreAllMocks();\n});\n",
        ),
    ];
    for (name, setup) in sources {
        let found = invariants(&jest_setup_project(name, setup));
        assert!(
            found.contains(&"console-guard".to_owned()),
            "{name}: a wrapper that forwards or silences is no guard: {found:?}"
        );
    }
}

/// carbon's config/jest-config-carbon/setup/setupAfterEnv.js console section, verbatim but for
/// the copyright header, the matcher setup and the chalk colouring: each console method is
/// replaced by a recorder, and a `global.beforeEach`/`global.afterEach` throws through
/// `formatConsoleCallStack` when a call was recorded. `restore_check` keeps or drops the
/// afterEach's own direct `throw` (the mock-restore check), so the helper alone is tested.
fn carbon_setup(restore_check: bool) -> String {
    let check = if restore_check {
        "    // eslint-disable-next-line no-console\n\
         \x20   if (console[methodName] !== patchedConsoleMethod) {\n\
         \x20     throw new Error(`Test did not restore a mock for console.${methodName}`);\n\
         \x20   }\n\n"
    } else {
        ""
    };
    format!(
        "import util from 'util';\n\n\
         const consoleMethods = ['error', 'warn', process.env.CI && 'log'].filter(\n  Boolean\n);\n\n\
         for (const methodName of consoleMethods) {{\n\
         \x20 const unexpectedConsoleCallStacks = [];\n\
         \x20 const patchedConsoleMethod = function (format, ...args) {{\n\
         \x20   const stack = new Error().stack;\n\
         \x20   unexpectedConsoleCallStacks.push([\n\
         \x20     stack.substr(stack.indexOf('\\n') + 1),\n\
         \x20     util.format(format, ...args),\n\
         \x20   ]);\n\
         \x20 }};\n\n\
         \x20 // eslint-disable-next-line no-console\n\
         \x20 console[methodName] = patchedConsoleMethod;\n\n\
         \x20 global.beforeEach(() => {{\n\
         \x20   if (unexpectedConsoleCallStacks.length > 0) {{\n\
         \x20     formatConsoleCallStack(unexpectedConsoleCallStacks, methodName);\n\
         \x20   }}\n\
         \x20   unexpectedConsoleCallStacks.length = 0;\n\
         \x20 }});\n\n\
         \x20 global.afterEach(() => {{\n\
         {check}\
         \x20   if (unexpectedConsoleCallStacks.length > 0) {{\n\
         \x20     formatConsoleCallStack(unexpectedConsoleCallStacks, methodName);\n\
         \x20   }}\n\
         \x20 }});\n\
         }}\n\n\
         function formatConsoleCallStack(unexpectedConsoleCallStacks, methodName) {{\n\
         \x20 const messages = unexpectedConsoleCallStacks.map(\n\
         \x20   ([stack, message]) => `${{message}}\\n${{stack}}`\n\
         \x20 );\n\
         \x20 const message = `Expected test not to call console.${{methodName}}()`;\n\n\
         \x20 throw new Error(`${{message}}\\n\\n${{messages.join('\\n\\n')}}`);\n\
         }}\n"
    )
}

#[test]
fn a_recording_console_checked_in_a_throwing_hook_is_a_guard() {
    for (name, restore_check) in [("fcs-carbon-full", true), ("fcs-carbon-helper", false)] {
        let found = invariants(&jest_setup_project(name, &carbon_setup(restore_check)));
        assert!(
            !found.contains(&"console-guard".to_owned()),
            "{name}: carbon's recorder checked in a throwing hook is a guard: {found:?}"
        );
    }
}

/// carbon's layout: root `jest.config.js` names `preset: 'jest-config-carbon'`, a workspace
/// package linked into `node_modules` whose `jest-preset.js` re-exports `index.js`, which loads
/// its setup through `resolve(__dirname, './setup/setupAfterEnv.js')`.
#[cfg(unix)]
fn carbon_preset_project(name: &str) -> PathBuf {
    let root = project(name);
    write(
        &root,
        "jest.config.js",
        "export default {\n\
         \x20 preset: 'jest-config-carbon',\n\
         \x20 testEnvironment: 'jsdom',\n\
         \x20 testMatch: [\n\
         \x20   '<rootDir>/**/__tests__/**/*.@(js|jsx|ts|tsx)',\n\
         \x20   '<rootDir>/**/*.(spec|test).@(js|jsx|ts|tsx)',\n\
         \x20 ],\n\
         };\n",
    );
    write(
        &root,
        "config/jest-config-carbon/package.json",
        r#"{ "name": "jest-config-carbon", "private": true, "type": "module", "main": "index.js" }"#,
    );
    write(
        &root,
        "config/jest-config-carbon/jest-preset.js",
        "import config from './index.js';\n\nexport default config;\n",
    );
    write(
        &root,
        "config/jest-config-carbon/index.js",
        "import { fileURLToPath } from 'url';\n\
         import { dirname, resolve } from 'path';\n\n\
         const __filename = fileURLToPath(import.meta.url);\n\
         const __dirname = dirname(__filename);\n\n\
         export default {\n\
         \x20 moduleFileExtensions: ['tsx', 'ts', 'js', 'json', 'node'],\n\
         \x20 setupFiles: [resolve(__dirname, './setup/setup.js')],\n\
         \x20 setupFilesAfterEnv: [resolve(__dirname, './setup/setupAfterEnv.js')],\n\
         \x20 testEnvironment: 'jsdom',\n\
         };\n",
    );
    write(
        &root,
        "config/jest-config-carbon/setup/setup.js",
        "global.__DEV__ = true;\n",
    );
    write(
        &root,
        "config/jest-config-carbon/setup/setupAfterEnv.js",
        &carbon_setup(true),
    );
    std::fs::create_dir_all(root.join("node_modules")).unwrap();
    std::os::unix::fs::symlink(
        "../config/jest-config-carbon",
        root.join("node_modules/jest-config-carbon"),
    )
    .unwrap();
    write(
        &root,
        "packages/react/src/__tests__/a-test.js",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    root
}

#[cfg(unix)]
#[test]
fn a_guard_reached_through_a_jest_preset_is_read() {
    let root = carbon_preset_project("fcs-carbon-preset");
    let found = findings(&root);
    let slugs = invariants(&root);
    assert!(
        !slugs.contains(&"console-guard".to_owned()),
        "the preset's setupFilesAfterEnv guards the console: {found:#?}"
    );
    assert_eq!(
        slugs,
        ["restore-mocks"],
        "the preset restores no mocks, decided not undecided: {found:#?}"
    );
}

/// ui-kitten's src/codemod/__e2e__/v5-app: a fixture app whose package.json carries a jest
/// block, with only app sources beside it — or, with `test`, one `__tests__/a.test.js` too.
fn fixture_app_project(name: &str, test: bool) -> PathBuf {
    let root = project(name);
    write(
        &root,
        "package.json",
        r#"{
  "name": "uikitten-v5-app",
  "version": "0.0.1",
  "private": true,
  "scripts": { "test": "jest" },
  "jest": {
    "preset": "react-native",
    "transformIgnorePatterns": [
      "node_modules/(?!((jest-)?react-native|@react-native(-community)?)/)"
    ]
  }
}"#,
    );
    write(
        &root,
        "App.tsx",
        "import React from 'react';\nexport default function App() { return null; }\n",
    );
    if test {
        write(
            &root,
            "__tests__/a.test.js",
            "it('adds', () => { expect(1 + 1).toBe(2) })\n",
        );
    }
    root
}

#[test]
fn a_gate_that_collects_no_test_file_is_silent() {
    let found = findings(&fixture_app_project("fcs-no-tests", false));
    assert!(
        found.is_empty(),
        "a gate that owns no test protects nothing: {found:#?}"
    );
    // With a test the gate is judged: its preset is not installed, so it is undecided.
    let found = findings(&fixture_app_project("fcs-one-test", true));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
}

#[test]
fn an_installed_jest_preset_that_is_a_require_leaves_the_gate_undecided() {
    // midway's packages: `preset: 'ts-jest'`, whose installed jest-preset.js is a require the
    // reader cannot see through. The gate's own setup file is read and guards nothing, which
    // does not say that the preset guards nothing either.
    let root = jest_setup_project("fcs-ts-jest", "export {};\n");
    write(
        &root,
        "package.json",
        r#"{ "name": "x", "jest": { "preset": "ts-jest", "setupFilesAfterEnv": ["<rootDir>/src/setupTests.js"] } }"#,
    );
    write(
        &root,
        "node_modules/ts-jest/package.json",
        r#"{ "name": "ts-jest", "main": "dist/index.js" }"#,
    );
    write(
        &root,
        "node_modules/ts-jest/jest-preset.js",
        "module.exports = require('./presets').defaults\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
    assert_eq!(
        found[0]["evidence"][0]["value"],
        "preset 'ts-jest' was not read whole: the export is not an object literal"
    );
}

#[cfg(unix)]
#[test]
fn a_workspace_jest_preset_that_is_a_call_leaves_the_gate_undecided() {
    // expo's packages: `preset: 'expo-module-scripts'`, a workspace package whose
    // jest-preset.cjs (verbatim below) is a call over spreads and requires. What it sets up is
    // not known, so neither is what the gate lacks.
    let root = project("fcs-expo-preset");
    write(
        &root,
        "packages/expo-camera/package.json",
        r#"{ "name": "expo-camera", "jest": { "preset": "expo-module-scripts" } }"#,
    );
    write(
        &root,
        "packages/expo-camera/src/__tests__/Camera-test.ts",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    write(
        &root,
        "packages/expo-module-scripts/package.json",
        r#"{ "name": "expo-module-scripts" }"#,
    );
    write(
        &root,
        "packages/expo-module-scripts/jest-preset.cjs",
        "const { withWatchPlugins } = require('jest-expo/config');\n\n\
         const createJestPreset = require('./createJestPreset.cjs');\n\n\
         module.exports = withWatchPlugins({\n\
         \x20 // Don't fail a package that ships the preset but has no test files yet.\n\
         \x20 passWithNoTests: true,\n\
         \x20 ...require('jest-expo/config/maxWorkers'),\n\
         \x20 projects: [\n\
         \x20   createJestPreset(require('jest-expo/ios/jest-preset')),\n\
         \x20   createJestPreset(require('jest-expo/android/jest-preset')),\n\
         \x20   createJestPreset(require('jest-expo/web/jest-preset')),\n\
         \x20   createJestPreset(require('jest-expo/node/jest-preset')),\n\
         \x20   // Remove sub-watch-plugins from the preset when using multi-project runner.\n\
         \x20 ].map(({ watchPlugins, ...config }) => config),\n\n\
         \x20 // See: https://jestjs.io/docs/configuration#prettierpath-string\n\
         \x20 prettierPath: require.resolve('jest-snapshot-prettier'),\n\
         });\n",
    );
    std::fs::create_dir_all(root.join("node_modules")).unwrap();
    std::os::unix::fs::symlink(
        "../packages/expo-module-scripts",
        root.join("node_modules/expo-module-scripts"),
    )
    .unwrap();
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
    assert_eq!(found[0]["file"], "packages/expo-camera/package.json");
    let unread = found[0]["evidence"][0]["value"].as_str().unwrap();
    assert!(
        unread.starts_with(
            "preset 'expo-module-scripts' (packages/expo-module-scripts/jest-preset.cjs) was \
             not read whole: "
        ),
        "{unread}"
    );
}

#[test]
fn a_project_another_run_loads_is_judged_even_with_no_test_yet() {
    // fumadocs: the root config runs `projects: ['packages/*']`; packages/create-app's own
    // config (verbatim) holds no test yet, but the root run loads it, so its setup governs
    // the next test written there (round 2 row 9, true).
    let root = project("fcs-project-of-run");
    write(
        &root,
        "vitest.config.ts",
        "import { defineConfig } from 'vitest/config';\n\n\
         export default defineConfig({\n\
         \x20 test: {\n\
         \x20   projects: ['packages/*'],\n\
         \x20 },\n\
         });\n",
    );
    let project_config = "import { defineProject } from 'vitest/config';\n\n\
         export default defineProject({\n\
         \x20 resolve: {\n\
         \x20   alias: {\n\
         \x20     '@/': new URL('./src/', import.meta.url).pathname,\n\
         \x20   },\n\
         \x20 },\n\
         });\n";
    write(
        &root,
        "packages/create-app/vitest.config.ts",
        project_config,
    );
    write(
        &root,
        "packages/create-app/src/index.ts",
        "export const x = 1;\n",
    );
    write(&root, "packages/core/vitest.config.ts", project_config);
    write(
        &root,
        "packages/core/src/a.test.ts",
        "import { it, expect } from 'vitest'\nit('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    let found = findings(&root);
    let at_create_app = found
        .iter()
        .filter(|finding| finding["file"] == "packages/create-app/vitest.config.ts")
        .count();
    assert_eq!(at_create_app, 2, "{found:#?}");
}

#[test]
fn clear_mocks_alone_or_an_after_all_restore_still_leaks() {
    // tududi backend/jest.upgrade.config.js and react-day-picker: clearMocks: true without
    // restoreMocks; ui-kitten's jest.setup.js: restoreAllMocks in an afterAll only.
    let root = jest_setup_project("fcs-clear-only", "export {};\n");
    write(
        &root,
        "package.json",
        r#"{ "name": "x", "jest": { "clearMocks": true, "setupFilesAfterEnv": ["<rootDir>/src/setupTests.js"] } }"#,
    );
    assert_eq!(invariants(&root), ["console-guard", "restore-mocks"]);
    let root = jest_setup_project(
        "fcs-after-all-restore",
        "afterAll(() => {\n  jest.restoreAllMocks();\n});\n",
    );
    assert_eq!(invariants(&root), ["console-guard", "restore-mocks"]);
}

#[test]
fn a_gate_whose_selection_the_reader_cannot_read_is_never_judged_empty() {
    // reanimated's plugin-oxc config (verbatim): a spread, a computed rootDir and a computed
    // setup entry. Its testMatch points under ../plugin, where two of its tests live; the
    // reader cannot follow that root, so it cannot say the gate collects nothing.
    let root = project("fcs-oxc-unread");
    write(&root, "plugin-oxc/jest.config.js", "const path = require('path');\n\nconst pluginDir = path.join(__dirname, '..', 'plugin');\n\nmodule.exports = {\n  ...require('../plugin/jest.config.js'),\n  rootDir: pluginDir,\n  testMatch: [\n    '<rootDir>/__tests__/plugin-bundleMode.test.ts',\n    '<rootDir>/__tests__/plugin-shared.test.ts',\n  ],\n  testNamePattern: '^(?!.*bundleless)',\n  setupFilesAfterEnv: [\n    ...(require('../plugin/jest.config.js').setupFilesAfterEnv ?? []),\n    path.join(__dirname, 'jest', 'captureEmittedFiles.js'),\n  ],\n  moduleNameMapper: {\n    '^\\\\.\\\\./index$': path.join(__dirname, 'jest', 'mockPluginVersion.js'),\n  },\n};\n");
    write(&root, "plugin/jest.config.js", "/** @type {import('jest').Config} */\nmodule.exports = {\n  testEnvironment: 'node',\n  setupFilesAfterEnv: ['<rootDir>/jest/setupSnapshots.js'],\n  testMatch: ['<rootDir>/__tests__/**/*.test.ts'],\n  transform: {\n    '^.+\\\\.(js|ts)$': [\n      'babel-jest',\n      {\n        configFile: false,\n        presets: [\n          ['@babel/preset-env', { targets: { node: 'current' } }],\n          '@babel/preset-typescript',\n        ],\n      },\n    ],\n  },\n};\n");
    write(
        &root,
        "plugin/jest/setupSnapshots.js",
        "export {};
",
    );
    for name in ["plugin-bundleMode", "plugin-shared"] {
        write(
            &root,
            &format!("plugin/__tests__/{name}.test.ts"),
            "it('adds', () => { expect(1 + 1).toBe(2) })
",
        );
    }
    let found = findings(&root);
    let oxc: Vec<&Value> = found
        .iter()
        .filter(|f| f["file"] == "plugin-oxc/jest.config.js")
        .collect();
    assert_eq!(oxc.len(), 1, "{found:#?}");
    assert_eq!(oxc[0]["outcome"], "could_not_decide", "{found:#?}");
}

#[cfg(unix)]
#[test]
fn a_jest_preset_whose_projects_are_calls_leaves_the_gate_undecided() {
    // expo's jest-expo: `preset: 'jest-expo/universal'`, whose jest-preset.js (verbatim) builds
    // each project with a call the reader does not follow. The gate is undecided, and the row
    // is filed at the config that names the preset, not at the preset.
    let root = project("fcs-expo-universal");
    write(
        &root,
        "packages/jest-expo/package.json",
        r#"{ "name": "jest-expo", "main": "src/index.js", "jest": { "preset": "jest-expo/universal" } }"#,
    );
    write(&root, "packages/jest-expo/universal/jest-preset.js", "const {\n  getWebPreset,\n  getNodePreset,\n  getIOSPreset,\n  getAndroidPreset,\n} = require('../config/getPlatformPreset');\nconst { withWatchPlugins } = require('../config/withWatchPlugins');\n\nmodule.exports = withWatchPlugins({\n  projects: [\n    // Create a new project for each platform.\n    getWebPreset(),\n    getNodePreset(),\n    getIOSPreset(),\n    getAndroidPreset(),\n  ],\n});\n");
    write(
        &root,
        "packages/jest-expo/src/__tests__/a-test.js",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    std::fs::create_dir_all(root.join("node_modules")).unwrap();
    std::os::unix::fs::symlink("../packages/jest-expo", root.join("node_modules/jest-expo"))
        .unwrap();
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
    assert_eq!(found[0]["file"], "packages/jest-expo/package.json");
}

#[test]
fn a_gate_whose_projects_value_the_reader_cannot_read_is_never_judged_empty() {
    // react-hook-form's scripts/jest/jest.config.js, verbatim: `projects: getProjects()`
    // selects src/**/__tests__ through a call. The reader cannot read that selection, so it
    // cannot say the gate collects nothing: the gate is filed as could-not-decide.
    let root = project("fcs-rhf-projects-call");
    write(&root, "scripts/jest/jest.config.js", "const jestDefaultConfig = {\n  clearMocks: true,\n  resetMocks: true,\n  restoreMocks: true,\n  rootDir: '.',\n  roots: ['<rootDir>/src'],\n  transformIgnorePatterns: ['[/\\\\\\\\]node_modules[/\\\\\\\\].+\\\\.(js|jsx)$'],\n};\n\nconst web = {\n  ...jestDefaultConfig,\n  displayName: {\n    name: 'Web',\n    color: 'cyan',\n  },\n  testMatch: ['**/__tests__/**/*.(spec|test).ts?(x)'],\n  transform: {\n    '^.+\\\\.tsx?$': '@swc/jest',\n  },\n  setupFilesAfterEnv: ['<rootDir>/scripts/jest/setup.ts'],\n  testEnvironment: 'jest-fixed-jsdom',\n  testEnvironmentOptions: {\n    customExportConditions: [''],\n  },\n};\n\nconst server = {\n  ...jestDefaultConfig,\n  displayName: {\n    name: 'Server',\n    color: 'blue',\n  },\n  testMatch: ['**/+([a-zA-Z]).server.(spec|test).ts?(x)'],\n  transform: {\n    '^.+\\\\.tsx?$': '@swc/jest',\n  },\n  testEnvironment: 'node',\n};\n\nconst getProjects = () => {\n  const testEnv = process.env.TEST_ENV;\n  if (!testEnv) {\n    return [web, server];\n  }\n\n  switch (testEnv) {\n    case 'web':\n      return [web];\n    case 'server':\n      return [server];\n  }\n};\n\nmodule.exports = {\n  collectCoverageFrom: [\n    '**/**/*.{ts,tsx}',\n    '!**/**/*.test.{ts,tsx}',\n    '!**/src/types/**',\n    '!**/node_modules/**',\n    '!**/dist/**',\n    '!**/__tests__/**',\n  ],\n  projects: getProjects(),\n};\n");
    write(
        &root,
        "src/__tests__/a.test.ts",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    let found = findings(&root);
    let gate: Vec<&Value> = found
        .iter()
        .filter(|f| f["file"] == "scripts/jest/jest.config.js")
        .collect();
    assert_eq!(gate.len(), 1, "{found:#?}");
    assert_eq!(gate[0]["outcome"], "could_not_decide", "{found:#?}");
}

#[cfg(unix)]
#[test]
fn a_gate_that_inherits_its_test_match_from_a_preset_is_never_judged_empty() {
    // carbon's jest-config-carbon testMatch (index.js, verbatim) collects `*-test.js`, which
    // Jest's default does not; a package config that sets only the preset runs those tests.
    let root = project("fcs-preset-test-match");
    write(
        &root,
        "packages/app/jest.config.js",
        "module.exports = { preset: 'jest-config-x' };\n",
    );
    write(
        &root,
        "packages/app/src/button-test.js",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    write(
        &root,
        "config/jest-config-x/package.json",
        r#"{ "name": "jest-config-x", "private": true, "main": "jest-preset.js" }"#,
    );
    write(
        &root,
        "config/jest-config-x/jest-preset.js",
        "module.exports = {\n\
         \x20 clearMocks: true,\n\
         \x20 testMatch: [\n\
         \x20   '<rootDir>/**/__tests__/**/*.js?(x)',\n\
         \x20   '<rootDir>/**/*.(spec|test).js?(x)',\n\
         \x20   '<rootDir>/**/*-(spec|test).js?(x)',\n\
         \x20 ],\n\
         };\n",
    );
    std::fs::create_dir_all(root.join("node_modules")).unwrap();
    std::os::unix::fs::symlink(
        "../config/jest-config-x",
        root.join("node_modules/jest-config-x"),
    )
    .unwrap();
    let found = invariants(&root);
    assert_eq!(found, ["console-guard", "restore-mocks"], "{found:?}");
}

#[test]
fn a_vitest_gate_with_a_root_is_never_judged_empty() {
    // Vitest resolves `include` from `root`, which the reader does not apply: this config's
    // tests live under `..`, so it cannot say the gate collects nothing.
    let root = project("fcs-vitest-root");
    write(
        &root,
        "config/vitest.config.ts",
        "import { defineConfig } from 'vitest/config';\n\n\
         export default defineConfig({ root: '..', test: { clearMocks: true } });\n",
    );
    write(
        &root,
        "src/a.test.ts",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    let found = invariants(&root);
    assert_eq!(found, ["console-guard", "restore-mocks"], "{found:?}");
}

#[test]
fn a_vitest_gate_with_a_test_root_is_never_judged_empty() {
    // Vitest also takes `root` inside `test`; it moves `include` as the top-level one does.
    let root = project("fcs-vitest-test-root");
    write(
        &root,
        "config/vitest.config.ts",
        "import { defineConfig } from 'vitest/config';\n\n\
         export default defineConfig({ test: { root: '..', clearMocks: true } });\n",
    );
    write(
        &root,
        "src/a.test.ts",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    let found = invariants(&root);
    assert_eq!(found, ["console-guard", "restore-mocks"], "{found:?}");
}

#[test]
fn a_recording_console_checked_in_a_throwing_before_each_is_a_guard() {
    // The review's beforeEach-only recorder: the calls of the previous test fail the next.
    let found = invariants(&jest_setup_project(
        "fcs-recorder-before-each",
        "const calls = [];\n\
         for (const m of ['error','warn']) {\n\
         \x20 console[m] = function (...a) { calls.push(a); };\n\
         \x20 beforeEach(() => { if (calls.length) { throw new Error('console called'); } });\n\
         }\n",
    ));
    assert!(
        !found.contains(&"console-guard".to_owned()),
        "a recorder checked in a throwing beforeEach is a guard: {found:?}"
    );
}

#[test]
fn a_recording_console_with_a_non_throwing_before_each_is_not_a_guard() {
    let found = invariants(&jest_setup_project(
        "fcs-recorder-before-each-quiet",
        "const calls = [];\n\
         for (const m of ['error','warn']) {\n\
         \x20 console[m] = function (...a) { calls.push(a); };\n\
         \x20 beforeEach(() => { if (calls.length) { calls.length = 0; } });\n\
         }\n",
    ));
    assert!(
        found.contains(&"console-guard".to_owned()),
        "a recorder nobody throws on is no guard: {found:?}"
    );
}

#[test]
fn a_console_wrapper_beside_an_unrelated_throwing_hook_is_not_a_guard() {
    // The review's repro: a filter-and-forward assignment, and an afterEach that throws for a
    // reason that has nothing to do with the console. Likewise a silencing `jest.fn()`.
    let sources = [
        (
            "fcs-forward-unrelated-hook",
            "const orig = console.error;\n\
             console.error = (...a) => { if (String(a[0]).includes('act(')) return; orig(...a); };\n\
             afterEach(() => { if (globalThis.__leak) throw new Error('leaked timer'); });\n",
        ),
        (
            "fcs-silence-unrelated-hook",
            "global.console.warn = jest.fn();\n\
             afterAll(() => { if (globalThis.__leak) throw new Error('leaked timer'); });\n",
        ),
    ];
    for (name, setup) in sources {
        let found = invariants(&jest_setup_project(name, setup));
        assert!(
            found.contains(&"console-guard".to_owned()),
            "{name}: an unrelated throwing hook does not make the wrapper a guard: {found:?}"
        );
    }
}

#[test]
fn a_recorder_checked_through_a_called_helper_is_a_guard() {
    // The second review's repros: the hook throws through a helper that reads the recorder.
    let sources = [
        (
            "fcs-recorder-helper-arrow",
            "const calls = [];\n\
             console.error = (...a) => { calls.push(a); };\n\
             const check = () => { if (calls.length) throw new Error('console'); };\n\
             afterEach(() => check());\n",
        ),
        (
            "fcs-recorder-helper-by-reference",
            "const calls = [];\n\
             console.error = (...a) => { calls.push(a); };\n\
             const check = () => { if (calls.length) throw new Error('console'); };\n\
             afterEach(check);\n",
        ),
        (
            "fcs-recorder-helper-function",
            "const calls = [];\n\
             function rec(...a) { calls.push(a); }\n\
             console.error = rec;\n\
             function check() { if (calls.length) { throw new Error('console'); } }\n\
             beforeEach(() => { check(); });\n",
        ),
    ];
    let wrong: Vec<_> = sources
        .iter()
        .filter(|(name, setup)| {
            invariants(&jest_setup_project(name, setup)).contains(&"console-guard".to_owned())
        })
        .map(|(name, _)| *name)
        .collect();
    assert!(
        wrong.is_empty(),
        "a recorder read by a throwing helper is a guard: {wrong:?}"
    );
}

#[test]
fn a_recorder_named_only_in_unrelated_text_is_not_a_guard() {
    // The second review: the recorder must be read, as an identifier, on the way to the throw.
    let sources = [
        (
            "fcs-recorder-name-collision",
            "const calls = [];\n\
             console.error = (...a) => { calls.push(a); };\n\
             afterEach(() => { if (globalThis.recalls) throw new Error('x'); });\n",
        ),
        (
            "fcs-recorder-in-comment",
            "const calls = [];\n\
             console.error = (...a) => { calls.push(a); };\n\
             afterEach(() => { /* no calls check */ if (globalThis.leak) throw new Error('x'); });\n",
        ),
        (
            "fcs-recorder-one-letter",
            "const l = [];\n\
             console.error = (...a) => { l.push(a); };\n\
             afterEach(() => { if (globalThis.leak) throw new Error('x'); });\n",
        ),
        (
            "fcs-mock-fn-console-in-message",
            "global.console.warn = jest.fn();\n\
             afterEach(() => { if (globalThis.leak) throw new Error('timer leaked, see console'); });\n",
        ),
        (
            "fcs-recorder-cleared-only",
            "const orig = console.error;\n\
             const seen = [];\n\
             console.error = (...a) => { seen.push(a); orig(...a); };\n\
             afterEach(() => { seen.length = 0; if (globalThis.leak) throw new Error('x'); });\n",
        ),
        (
            // A silencing spy pairs only with an after hook, never a throwing beforeEach.
            "fcs-spy-silence-before-each",
            "jest.spyOn(console, 'error').mockImplementation(() => {});\n\
             beforeEach(() => { if (globalThis.leak) throw new Error('x'); });\n",
        ),
    ];
    let wrong: Vec<_> = sources
        .iter()
        .filter(|(name, setup)| {
            !invariants(&jest_setup_project(name, setup)).contains(&"console-guard".to_owned())
        })
        .map(|(name, _)| *name)
        .collect();
    assert!(
        wrong.is_empty(),
        "no read of the recorder leads to the throw: {wrong:?}"
    );
}

/// Runs each `(name, setup)` and returns the names whose console-guard presence is not
/// `want_finding`.
fn console_guard_mismatches(sources: &[(&str, &str)], want_finding: bool) -> Vec<String> {
    sources
        .iter()
        .filter(|(name, setup)| {
            invariants(&jest_setup_project(name, setup)).contains(&"console-guard".to_owned())
                != want_finding
        })
        .map(|(name, _)| (*name).to_owned())
        .collect()
}

#[test]
fn a_recorder_checked_with_expect_is_a_guard() {
    // #394's review reproduction: an assertion fails the test without an explicit throw.
    let root = jest_setup_project(
        "fcs-recorder-expect",
        "const calls = [];\n\
         console.error = (...a) => { calls.push(a); };\n\
         afterEach(() => expect(calls).toEqual([]));\n",
    );
    let found = invariants(&root);
    assert!(
        !found.contains(&"console-guard".to_owned()),
        "an assertion on the recorder fails on unexpected console calls: {found:?}"
    );
}

#[test]
fn a_recorder_checked_through_an_object_method_is_a_guard() {
    // #394's object-method reproduction, also executed under Vitest with a console probe.
    let root = jest_setup_project(
        "fcs-recorder-method",
        "const calls = [];\n\
         console.error = (...a) => { calls.push(a); };\n\
         const h = { check() { if (calls.length) throw new Error('console'); } };\n\
         afterEach(() => h.check());\n",
    );
    let found = invariants(&root);
    assert!(
        !found.contains(&"console-guard".to_owned()),
        "a reachable object method checks the recorder: {found:?}"
    );
}

#[test]
fn a_recorder_checked_through_an_alias_is_a_guard() {
    // #394's alias reproduction, executed under Vitest with a console probe.
    let root = jest_setup_project(
        "fcs-recorder-alias",
        "const calls = [];\n\
         console.error = (...a) => { calls.push(a); };\n\
         const rec = calls;\n\
         afterEach(() => { if (rec.length) throw new Error('console'); });\n",
    );
    let found = invariants(&root);
    assert!(
        !found.contains(&"console-guard".to_owned()),
        "an alias preserves the recorder's identity: {found:?}"
    );
}

#[test]
fn a_recorder_checked_through_an_imported_helper_is_a_guard() {
    // #394's imported-helper reproduction, executed under Vitest with a console probe.
    let root = jest_setup_project(
        "fcs-recorder-imported",
        "import { check } from './check.js';\n\
         const calls = [];\n\
         console.error = (...a) => { calls.push(a); };\n\
         afterEach(() => check(calls));\n",
    );
    write(
        &root,
        "src/check.js",
        "export function check(calls) { if (calls.length) throw new Error('console'); }\n",
    );
    let found = invariants(&root);
    assert!(
        !found.contains(&"console-guard".to_owned()),
        "an imported helper can fail the hook: {found:?}"
    );
}

#[test]
fn a_caught_helper_failure_is_not_a_console_guard() {
    // Real Vitest probe: both tests pass when the hook catches the helper's failure.
    let sources = [
        (
            "fcs-recorder-method-caught",
            "const calls = [];\n\
             console.error = (...a) => { calls.push(a); };\n\
             const h = { check() { if (calls.length) throw new Error('console'); } };\n\
             afterEach(() => { try { h.check(); } catch {} });\n",
        ),
        (
            "fcs-recorder-import-caught",
            "import { check } from './check.js';\n\
             const calls = [];\n\
             console.error = (...a) => { calls.push(a); };\n\
             afterEach(() => { try { check(calls); } catch {} });\n",
        ),
    ];
    for (name, setup) in sources {
        let root = jest_setup_project(name, setup);
        write(
            &root,
            "src/check.js",
            "export function check(calls) { if (calls.length) throw new Error('console'); }\n",
        );
        let found = invariants(&root);
        assert!(
            found.contains(&"console-guard".to_owned()),
            "{name}: catching the check lets console calls pass: {found:?}"
        );
    }
}

/// Check sources whose outcomes were recorded by running a real Vitest console probe.
fn check_console_reproductions(names: &[&str]) {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/console-recorder/cases.json")).unwrap();
    for name in names {
        let case = cases.iter().find(|case| case["name"] == *name).unwrap();
        let root = project(&format!("fcs-recorded-{name}"));
        write(
            &root,
            "package.json",
            r#"{ "name": "recorder", "jest": { "setupFilesAfterEnv": ["<rootDir>/src/setup.js"] } }"#,
        );
        write(&root, "src/setup.js", case["setup"].as_str().unwrap());
        write(&root, "src/probe.test.js", "it('probe', () => {});\n");
        for (file, source) in case["helpers"].as_object().unwrap() {
            write(&root, &format!("src/{file}"), source.as_str().unwrap());
        }
        let found = invariants(&root);
        let guard = !found.contains(&"console-guard".to_owned());
        assert_eq!(
            guard,
            case["exit"] == 1,
            "{name}: Spirolo must agree with the executed console probe: {found:?}"
        );
    }
}

#[test]
fn an_object_method_passed_to_a_hook_by_reference_is_a_guard() {
    check_console_reproductions(&["method-reference"]);
}

#[test]
fn recorder_guards_compose_across_aliases_methods_and_imports() {
    check_console_reproductions(&[
        "alias-expect",
        "alias-chain-member",
        "method-expect",
        "import-renamed-barrel",
        "import-default",
        "import-namespace",
    ]);
}

#[test]
fn an_imported_assertion_checks_the_recorder_passed_to_it() {
    check_console_reproductions(&[
        "import-expect",
        "import-unrelated-expect",
        "import-forward-expect",
        "import-capture",
        "import-default-object",
        "method-alias",
        "import-expect-alias",
    ]);
}

#[test]
fn an_assertion_on_a_console_mock_checks_its_recorded_calls() {
    check_console_reproductions(&["mock-expect", "mock-unrelated-expect"]);
}

#[test]
fn a_recursive_silencing_helper_terminates_and_stays_a_finding() {
    check_console_reproductions(&["import-recursive-silencing"]);
}

#[test]
fn a_helper_reached_by_call_reference_or_inside_a_catch_still_reads_the_recorder() {
    // Adversarial review of #394: main followed these helpers; a caught call still reads.
    check_console_reproductions(&[
        "helper-call-method",
        "helper-call-argument",
        "helper-array-reference",
        "caught-read-then-throw",
        "caught-read-in-callback",
    ]);
}

#[test]
fn a_recorder_property_copied_at_load_is_not_the_recorder() {
    // Adversarial review of #394: `const n = calls.length` is a number fixed at load.
    check_console_reproductions(&[
        "alias-property-snapshot",
        "alias-snapshot-argument",
        "import-default-snapshot",
        "argument-property-live",
        "hook-local-property",
    ]);
}

#[test]
fn a_recorder_imported_from_a_module_the_walk_cannot_follow_is_still_a_guard() {
    // Review of #394: an `export *` barrel or a CommonJS module ends the walk; the push and
    // the read still share the setup's import binding, as they did on main.
    check_console_reproductions(&["import-export-all", "import-commonjs"]);
}

#[test]
fn unrelated_assertions_and_silencing_helpers_stay_findings() {
    check_console_reproductions(&[
        "method-unused",
        "method-caught",
        "expect-unrelated",
        "expect-incomplete",
        "expect-caught",
        "expect-shadowed",
        "alias-shadowed",
        "import-silencing",
        "import-caught",
        "method-deferred-reference",
        "import-deferred-reference",
    ]);
}

#[test]
fn a_recorder_read_anywhere_on_the_way_to_a_throw_is_a_guard() {
    // The third review's shapes (early return, a value read first, `&&` into a throwing
    // helper, a member-path recorder), then variants of each with other names, nesting and
    // function styles.
    let sources = [
        (
            "fcs-r3-early-return",
            "const calls = [];\nconsole.error = (...a) => { calls.push(a); };\n\
             afterEach(() => { if (calls.length === 0) return; throw new Error('c'); });\n",
        ),
        (
            "fcs-r3-value-first",
            "const calls = [];\nconsole.error = (...a) => { calls.push(a); };\n\
             afterEach(() => { const n = calls.length; if (n) throw new Error('c'); });\n",
        ),
        (
            "fcs-r3-and-helper",
            "const calls = [];\nconsole.error = (...a) => { calls.push(a); };\n\
             afterEach(() => { calls.length && fail(); });\n\
             function fail() { throw new Error('c'); }\n",
        ),
        (
            "fcs-r3-member-path",
            "const store = { calls: [] };\nconsole.error = (...a) => { store.calls.push(a); };\n\
             afterEach(() => { if (store.calls.length) throw new Error('c'); });\n",
        ),
        (
            "fcs-gen-early-return-function",
            "var logged = [];\n\
             global.console.warn = function () { logged.push(Array.from(arguments)); };\n\
             afterEach(function () {\n  if (!logged.length) {\n    return;\n  }\n\
             \x20 const message = logged.map(String).join('\\n');\n\
             \x20 logged = [];\n  throw new Error(message);\n});\n",
        ),
        (
            "fcs-gen-ternary-nested-helpers",
            "const seenErrors = [];\n\
             function record(...args) { seenErrors.push(args); }\n\
             console.error = record;\n\
             const explode = (count) => { throw new Error(`${count} console errors`); };\n\
             const verify = () => (seenErrors.length > 0 ? explode(seenErrors.length) : undefined);\n\
             describe('all', () => {});\n\
             beforeEach(() => { verify(); });\n",
        ),
        (
            "fcs-gen-loop-and-deep-member",
            "const state = { console: { errors: [] } };\n\
             for (const level of ['error', 'warn']) {\n\
             \x20 console[level] = (...args) => state.console.errors.push({ level, args });\n\
             }\n\
             afterAll(function check() {\n\
             \x20 for (const entry of state.console.errors) {\n\
             \x20   throw new Error(entry.level);\n\
             \x20 }\n});\n",
        ),
        (
            "fcs-gen-helper-cycle",
            "const msgs = [];\nconsole.error = (m) => { msgs.push(m); };\n\
             function a(depth) { if (depth > 3) return; b(depth + 1); }\n\
             function b(depth) { a(depth); if (msgs.length) { throw new Error('x'); } }\n\
             afterEach(() => a(0));\n",
        ),
        (
            "fcs-gen-mock-read",
            "global.console.error = jest.fn();\n\
             afterEach(() => {\n\
             \x20 const { calls } = console.error.mock;\n\
             \x20 if (calls.length) throw new Error('console.error was called');\n});\n",
        ),
    ];
    let wrong = console_guard_mismatches(&sources, false);
    assert!(
        wrong.is_empty(),
        "a recorder read with a reachable throw is a guard: {wrong:?}"
    );
}

#[test]
fn a_shadowed_cleared_or_deferred_recorder_is_not_a_guard() {
    let sources = [
        (
            // The third review's shadowing: a local of the same name is not the recorder.
            "fcs-r3-shadow-local",
            "const calls = [];\nconsole.error = (...a) => { calls.push(a); };\n\
             afterEach(() => { const calls = globalThis.leaks || []; if (calls.length) throw new Error('x'); });\n",
        ),
        (
            "fcs-r3-shadow-param",
            "const calls = [];\nconsole.error = (...a) => { calls.push(a); };\n\
             function check(calls) { if (calls.length) throw new Error('x'); }\n\
             afterEach(() => check(globalThis.leaks));\n",
        ),
        (
            "fcs-gen-shadow-function-param",
            "let buffer = [];\n\
             console.warn = function (msg) { buffer.push(msg); };\n\
             const assertEmpty = function (buffer) {\n  if (buffer.length > 0) {\n    throw new Error('pending');\n  }\n};\n\
             beforeEach(function () { assertEmpty(globalThis.queue); buffer.length = 0; });\n",
        ),
        (
            "fcs-gen-cleared-only",
            "const entries = [];\n\
             console.error = function (...x) { entries.push(x); };\n\
             afterEach(() => { entries.splice(0); if (globalThis.timerLeak) { throw new Error('t'); } });\n",
        ),
        (
            "fcs-gen-reassign-only",
            "let entries = [];\n\
             console.error = (...x) => entries.push(x);\n\
             afterEach(function () { entries = []; if (globalThis.timerLeak) throw new Error('t'); });\n",
        ),
        (
            "fcs-gen-deferred-throw",
            "const errs = [];\nconsole.error = (e) => { errs.push(e); };\n\
             afterEach(() => { if (errs.length) { setTimeout(() => { throw new Error('late'); }, 0); } });\n",
        ),
        (
            "fcs-gen-caught-throw",
            "const errs = [];\nconsole.error = (e) => { errs.push(e); };\n\
             afterEach(() => { try { if (errs.length) throw new Error('x'); } catch (e) { console.log(e); } });\n",
        ),
    ];
    let wrong = console_guard_mismatches(&sources, true);
    assert!(
        wrong.is_empty(),
        "no read of the recorder reaches an escaping throw: {wrong:?}"
    );
}

#[test]
fn a_file_level_row_annotates_its_file_without_a_line() {
    // The two runner invariants anchor at the setup file, not at a line in it: GitHub's
    // lines are 1-based, so the annotation names the file and leaves `line` out (#542).
    let root = project("fcs-annotations-file-level");
    write(
        &root,
        "vitest.config.ts",
        "import { defineConfig } from 'vitest/config'\n\
         export default defineConfig({\n\
         \x20 test: { include: ['src/**/*.test.ts'], setupFiles: ['./src/setup.ts'] },\n\
         })\n",
    );
    write(&root, "src/setup.ts", "export const nothing = true\n");
    write(
        &root,
        "src/example.test.ts",
        "import { it, expect } from 'vitest'\n\
         it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    let output = spirolo()
        .args([
            "check",
            "--all",
            "--format",
            "github-annotations",
            "--rule",
            "fail-closed-setup",
        ])
        .arg(&root)
        .output()
        .unwrap();
    let report = String::from_utf8(output.stdout).unwrap();
    let rows: Vec<&str> = report.lines().filter(|l| l.starts_with("::")).collect();
    assert_eq!(rows.len(), 2, "{report}");
    for row in rows {
        assert!(
            row.starts_with("::notice file=src/setup.ts,title="),
            "{row}"
        );
    }
}

/// A Jest setup file that guards the console: a spy on `console.error` that throws.
const GUARDING_SETUP: &str = "beforeEach(() => {\n\
     \x20 jest.spyOn(console, 'error').mockImplementation((...args) => {\n\
     \x20   throw new Error(args.join(' '));\n\
     \x20 });\n\
     });\n";

#[test]
fn a_setup_file_written_with_root_dir_beside_the_config_is_read() {
    // `<rootDir>/jest.setup.js` names a file directly in the root directory, with no
    // directory in the path.
    let root = project("fcs-root-dir-setup");
    write(
        &root,
        "jest.config.js",
        "module.exports = {\n\
         \x20 testEnvironment: 'jsdom',\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/jest.setup.js'],\n\
         };\n",
    );
    write(&root, "jest.setup.js", GUARDING_SETUP);
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found, Vec::<Value>::new(), "{found:#?}");
}

#[test]
fn root_dir_in_a_package_config_is_the_directory_of_that_config() {
    // Jest's `<rootDir>` is the directory of the config that writes it, not the directory
    // the analysis started in. The setup file below exists only in the package.
    let root = project("fcs-root-dir-package");
    write(
        &root,
        "packages/app/jest.config.js",
        "module.exports = {\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/test/setup.js'],\n\
         };\n",
    );
    write(&root, "packages/app/test/setup.js", GUARDING_SETUP);
    write(
        &root,
        "packages/app/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found, Vec::<Value>::new(), "{found:#?}");
}

#[test]
fn root_dir_follows_the_root_dir_the_config_sets() {
    // A config that sets `rootDir` moves `<rootDir>` with it.
    let root = project("fcs-root-dir-explicit");
    write(
        &root,
        "jest.config.js",
        "module.exports = {\n\
         \x20 rootDir: 'src',\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/setup.js'],\n\
         };\n",
    );
    write(&root, "src/setup.js", GUARDING_SETUP);
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found, Vec::<Value>::new(), "{found:#?}");
}

#[test]
fn a_listed_setup_file_that_cannot_be_opened_is_one_could_not_decide_row() {
    // The config names a setup file the reader cannot open, so what that file
    // guards is not known. One undecided row names the file; no safeguard is called missing.
    let root = project("fcs-setup-not-opened");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFilesAfterEnv: ['./generated/jest.setup.js'] };\n",
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide");
    assert_eq!(found[0]["file"], "jest.config.js");
    assert_eq!(
        found[0]["message"],
        "a setup file the runner config lists was not read, so its setup invariants \
         are undecided"
    );
    assert_eq!(
        found[0]["evidence"],
        serde_json::json!([{
            "key": "unread",
            "value": "setup file './generated/jest.setup.js' was not read",
        }]),
    );
}

#[test]
fn a_setup_file_named_as_a_package_is_not_opened_and_the_gate_stays_decided() {
    // A bare specifier (`jest-canvas-mock`) is a package, which the reader does not open.
    // That is unchanged: the gate is judged on the files it can read.
    let root = project("fcs-setup-package");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFiles: ['jest-canvas-mock'] };\n",
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = invariants(&root);
    assert_eq!(found, ["console-guard", "restore-mocks"], "{found:?}");
}

/// The findings of a project with one Jest config at `config_path`, a guarding setup file
/// at `setup_path` and one test in the config's package.
fn jest_config_findings(
    name: &str,
    config_path: &str,
    config: &str,
    setup_path: &str,
) -> Vec<Value> {
    let root = project(name);
    write(&root, config_path, config);
    write(&root, setup_path, GUARDING_SETUP);
    let package = Path::new(config_path)
        .parent()
        .unwrap()
        .join("src/a.test.js");
    write(
        &root,
        package.to_str().unwrap(),
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    findings(&root)
}

#[test]
fn root_dir_set_by_a_package_config_is_read_from_that_package() {
    // `rootDir: 'src'` in `packages/app/jest.config.js` is `packages/app/src`.
    let found = jest_config_findings(
        "fcs-root-dir-explicit-package",
        "packages/app/jest.config.js",
        "module.exports = {\n\
         \x20 rootDir: 'src',\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/setup.js'],\n\
         };\n",
        "packages/app/src/setup.js",
    );
    assert_eq!(found, Vec::<Value>::new(), "{found:#?}");
}

#[test]
fn root_dir_written_without_a_slash_after_it_is_read() {
    let found = jest_config_findings(
        "fcs-root-dir-no-slash",
        "jest.config.js",
        "module.exports = {\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['<rootDir>jest.setup.js'],\n\
         };\n",
        "jest.setup.js",
    );
    assert_eq!(found, Vec::<Value>::new(), "{found:#?}");
}

#[test]
fn a_setup_file_named_as_a_module_of_a_package_leaves_the_gate_decided() {
    // `@testing-library/jest-dom/extend-expect` and `jest-extended/all` have a slash in
    // them and are modules of packages, not paths. They are not opened, and not finding
    // them says nothing: the gate is judged on the setup file it can read, which guards
    // nothing here.
    let root = project("fcs-setup-package-module");
    write(
        &root,
        "jest.config.js",
        "module.exports = {\n\
         \x20 setupFilesAfterEnv: [\n\
         \x20   '@testing-library/jest-dom/extend-expect',\n\
         \x20   'jest-extended/all',\n\
         \x20   './jest.setup.js',\n\
         \x20 ],\n\
         };\n",
    );
    write(&root, "jest.setup.js", "export {};\n");
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(
        invariants(&root),
        ["console-guard", "restore-mocks"],
        "{found:#?}"
    );
    assert!(
        found.iter().all(|finding| finding["outcome"] == "finding"),
        "{found:#?}"
    );
}

#[test]
fn a_setup_file_listed_twice_and_not_opened_is_named_once() {
    // The gate lists each spelling once, whichever keys name it. Both files are looked for
    // inside the project: `packages/app/generated/setup.js` and `packages/shared/setup.js`.
    let root = project("fcs-setup-not-opened-twice");
    write(
        &root,
        "packages/app/jest.config.js",
        "module.exports = {\n\
         \x20 setupFiles: ['./generated/setup.js'],\n\
         \x20 setupFilesAfterEnv: ['./generated/setup.js', '../shared/setup.js'],\n\
         };\n",
    );
    write(
        &root,
        "packages/app/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        found[0]["evidence"][0]["value"],
        "setup file './generated/setup.js' was not read; \
         setup file '../shared/setup.js' was not read",
    );
}

#[test]
fn a_config_the_reader_cannot_read_whole_names_only_what_it_could_not_read() {
    // `rootDir` is not read here, so the reader does not know where `<rootDir>` points and
    // does not claim that the setup file was not read.
    let root = project("fcs-opaque-and-setup");
    write(
        &root,
        "jest.config.js",
        "module.exports = {\n\
         \x20 rootDir: somewhere(),\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/jest.setup.js'],\n\
         };\n",
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide");
    assert_eq!(
        found[0]["evidence"][0]["value"],
        "`rootDir` is not a static project-relative path",
    );
    // The model records no unopened file either.
    let output = spirolo()
        .args(["check", "--all", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let gates = json["gates"].as_array().unwrap();
    assert!(
        gates.iter().any(|gate| gate["source"] == "jest.config.js"),
        "{gates:#?}"
    );
    assert!(
        gates.iter().all(|gate| gate["setup"]["unopened"].is_null()),
        "{gates:#?}"
    );
}

#[test]
fn a_vitest_config_does_not_read_root_dir_as_a_token() {
    // `<rootDir>` is Jest's. On a Vitest config the spelling is read from the directory the
    // analysis started in, and never from the config's `rootDir`.
    let root = project("fcs-vitest-root-dir");
    write(
        &root,
        "packages/app/vitest.config.ts",
        "import { defineConfig } from 'vitest/config';\n\n\
         export default defineConfig({\n\
         \x20 test: { restoreMocks: true, setupFiles: ['<rootDir>/test/setup.ts'] },\n\
         });\n",
    );
    write(
        &root,
        "packages/app/test/setup.ts",
        "vi.spyOn(console, 'error').mockImplementation(() => { throw new Error('logged'); });\n",
    );
    write(
        &root,
        "packages/app/src/a.test.ts",
        "it('adds', () => { expect(1 + 1).toBe(2) })\n",
    );
    assert_eq!(invariants(&root), ["console-guard"]);
}

#[test]
fn a_plain_or_absolute_setup_path_that_is_not_found_leaves_the_gate_decided() {
    // Only a relative or `<rootDir>` path is the config's own word for a file in the
    // project. A plain path may be a preset's or a package's, so it is not recorded.
    let root = project("fcs-plain-not-found");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFiles: ['test/missing.js', '/nowhere/at/all/setup.js'] };\n",
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    assert_eq!(invariants(&root), ["console-guard", "restore-mocks"]);
}

#[test]
fn a_root_dir_setup_file_that_is_not_found_is_one_could_not_decide_row() {
    // The issue's second half, on its own spelling: `<rootDir>/…` is Jest's word for a file
    // of the project, so a missing one leaves the config undecided.
    let root = project("fcs-root-dir-not-found");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFilesAfterEnv: ['<rootDir>/generated/setup.js'] };\n",
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide");
    assert_eq!(
        found[0]["evidence"][0]["value"],
        "setup file '<rootDir>/generated/setup.js' was not read",
    );
}

#[test]
fn an_absolute_setup_path_inside_the_project_that_is_not_found_leaves_the_gate_decided() {
    // An absolute path in a config is written for one machine. The reader does not take
    // its absence on this one as a fact about the project.
    let root = project("fcs-absolute-not-found");
    let missing = root.join("generated/setup.js");
    write(
        &root,
        "jest.config.js",
        &format!(
            "module.exports = {{ setupFiles: ['{}'] }};\n",
            missing.display()
        ),
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    assert_eq!(invariants(&root), ["console-guard", "restore-mocks"]);
}

#[test]
fn a_setup_file_outside_the_analysed_directory_is_one_could_not_decide_row() {
    // The analysis starts in the package, and its setup file is one directory up. The file
    // is not read, so the package is not judged as if it had no setup.
    let root = project("fcs-setup-outside");
    write(
        &root,
        "packages/app/jest.config.js",
        "module.exports = { setupFilesAfterEnv: ['../shared/setup.js'] };\n",
    );
    write(&root, "packages/shared/setup.js", GUARDING_SETUP);
    write(
        &root,
        "packages/app/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let package = root.join("packages/app");
    policy_support::info(&package);
    let found = findings(&package);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide");
    assert_eq!(
        found[0]["evidence"][0]["value"],
        "setup file '../shared/setup.js' was not read",
    );
}

#[test]
fn a_setup_file_written_without_its_extension_is_undecided_and_the_row_says_why() {
    // The runner completes `./jest.setup` to `jest.setup.js`. The reader opens the path as
    // written, so it says it did not read the file and names that cause.
    let root = project("fcs-setup-no-extension");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFilesAfterEnv: ['./jest.setup'] };\n",
    );
    write(&root, "jest.setup.js", GUARDING_SETUP);
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide");
    let explain = found[0]["explain"].as_str().unwrap();
    assert!(
        explain.contains("setup file './jest.setup' was not read")
            && explain.contains("written without its extension"),
        "{explain}"
    );
}

#[test]
fn a_plain_path_in_a_dot_directory_that_is_not_found_leaves_the_gate_decided() {
    // `.config/setup.js` starts with a dot and is a plain path, not a relative one.
    let root = project("fcs-dot-directory");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFiles: ['.config/setup.js'] };\n",
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    assert_eq!(invariants(&root), ["console-guard", "restore-mocks"]);
}

#[cfg(unix)]
#[test]
fn a_setup_file_a_preset_lists_that_is_not_found_leaves_the_gate_undecided() {
    // The preset names a setup file nobody read: what it guards is not known, whether the
    // path is spelled for whoever uses the preset or from the preset's own directory.
    let root = carbon_preset_project("fcs-preset-setup-not-found");
    write(
        &root,
        "config/jest-config-carbon/index.js",
        "export default {\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/generated/setup.js'],\n\
         \x20 testEnvironment: 'jsdom',\n\
         };\n",
    );
    let unread = |root: &Path| {
        let found = findings(root);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
        found[0]["evidence"][0]["value"].clone()
    };
    assert_eq!(
        unread(&root),
        "setup file '<rootDir>/generated/setup.js' that preset 'jest-config-carbon' lists was \
         not read"
    );
    write(
        &root,
        "config/jest-config-carbon/index.js",
        "export default { setupFilesAfterEnv: ['./setup/missing.js'] };\n",
    );
    assert_eq!(
        unread(&root),
        "setup file './setup/missing.js' that preset 'jest-config-carbon' lists was not read"
    );
}

/// A Jest config shared through `require`, which sets `rootDir: __dirname` and lists
/// `<rootDir>/<setup>`.
fn dirname_base(setup: &str) -> String {
    format!(
        "module.exports = {{\n\
         \x20 rootDir: __dirname,\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/{setup}'],\n\
         }};\n"
    )
}

#[test]
fn root_dir_dirname_in_a_shared_config_is_the_directory_of_that_config() {
    // `__dirname` is evaluated in `jest.base.js`, so `<rootDir>` is the root, and Jest loads
    // the root's `test/setup.js`, which guards nothing. The package's own `test/setup.js`
    // guards the console but is not loaded.
    let root = project("fcs-dirname-base-at-root");
    write(&root, "jest.base.js", &dirname_base("test/setup.js"));
    write(&root, "test/setup.js", "// nothing guarded\n");
    write(
        &root,
        "packages/a/jest.config.js",
        "module.exports = require('../../jest.base.js');\n",
    );
    write(&root, "packages/a/test/setup.js", GUARDING_SETUP);
    write(
        &root,
        "packages/a/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = invariants(&root);
    assert_eq!(found, ["console-guard"], "{found:?}");
}

#[test]
fn root_dir_dirname_in_a_shared_config_in_a_subdirectory_is_that_subdirectory() {
    // The shared config lives in `config/`: `<rootDir>/setup.js` is `config/setup.js`, which
    // guards the console, not the package's `setup.js`, which does not.
    let root = project("fcs-dirname-base-in-config");
    write(&root, "config/jest.base.js", &dirname_base("setup.js"));
    write(&root, "config/setup.js", GUARDING_SETUP);
    write(
        &root,
        "packages/a/jest.config.js",
        "module.exports = require('../../config/jest.base.js');\n",
    );
    write(&root, "packages/a/setup.js", "// nothing guarded\n");
    write(
        &root,
        "packages/a/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = invariants(&root);
    assert_eq!(found, Vec::<String>::new(), "{found:?}");
}

#[test]
fn root_dir_dirname_a_package_config_sets_itself_wins_over_the_shared_one() {
    // The package sets its own `rootDir: __dirname` after the shared config, so `<rootDir>`
    // is the package, whose `test/setup.js` guards the console. The root's does not.
    let root = project("fcs-dirname-package-wins");
    write(&root, "jest.base.js", &dirname_base("test/setup.js"));
    write(&root, "test/setup.js", "// nothing guarded\n");
    write(
        &root,
        "packages/a/jest.config.js",
        "module.exports = Object.assign({}, require('../../jest.base.js'), { rootDir: __dirname });\n",
    );
    write(&root, "packages/a/test/setup.js", GUARDING_SETUP);
    write(
        &root,
        "packages/a/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found, Vec::<Value>::new(), "{found:#?}");
}

#[test]
fn root_dir_dirname_in_a_shared_config_outside_the_analysed_directory_is_undecided() {
    // Only `app/` is analysed. Its config takes `rootDir: __dirname` from a file above it,
    // so `<rootDir>/test/setup.js` is a file the reader does not read: one undecided row
    // names it, and `app/test/setup.js`, which Jest does not load, is not read in its place.
    let root = project("fcs-dirname-base-outside");
    write(&root, "jest.base.js", &dirname_base("test/setup.js"));
    write(
        &root,
        "app/jest.config.js",
        "module.exports = require('../jest.base.js');\n",
    );
    write(&root, "app/test/setup.js", GUARDING_SETUP);
    write(
        &root,
        "app/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root.join("app"));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
    assert_eq!(
        found[0]["evidence"],
        serde_json::json!([{
            "key": "unread",
            "value": "setup file '<rootDir>/test/setup.js' was not read",
        }]),
    );
}

#[test]
fn root_dir_dirname_outside_the_analysed_directory_leaves_the_rest_of_the_gate_decided() {
    // The shared config above `app/` lists no `<rootDir>` setup file: where rootDir is does
    // not change what the setup guards, so the gate is judged.
    let root = project("fcs-dirname-base-outside-no-setup");
    write(
        &root,
        "jest.base.js",
        "module.exports = { rootDir: __dirname, restoreMocks: true };\n",
    );
    write(
        &root,
        "app/jest.config.js",
        "module.exports = require('../jest.base.js');\n",
    );
    write(
        &root,
        "app/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found: Vec<_> = findings(&root.join("app"))
        .iter()
        .map(|finding| finding["outcome"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(found, ["finding"], "{found:?}");
}

#[test]
fn a_package_root_dir_wins_over_a_shared_config_outside_the_analysed_directory() {
    // `app/` sets its own `rootDir: __dirname` after the shared config above it, so
    // `<rootDir>/test/setup.js` is `app/test/setup.js`, which guards the console.
    let root = project("fcs-dirname-outside-package-wins");
    write(&root, "jest.base.js", &dirname_base("test/setup.js"));
    write(
        &root,
        "app/jest.config.js",
        "module.exports = Object.assign({}, require('../jest.base.js'), { rootDir: __dirname });\n",
    );
    write(&root, "app/test/setup.js", GUARDING_SETUP);
    write(
        &root,
        "app/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root.join("app"));
    assert_eq!(found, Vec::<Value>::new(), "{found:#?}");
}

#[test]
fn a_gate_whose_root_dir_is_outside_the_analysed_directory_is_not_taken_to_collect_nothing() {
    // `app/tools/jest.config.js` takes `rootDir: __dirname` from a file above `app/`. Jest
    // collects from there, `app/src` included, so the gate is judged although no test sits
    // under its own directory.
    let root = project("fcs-dirname-outside-collects");
    write(
        &root,
        "jest.base.js",
        "module.exports = { rootDir: __dirname, restoreMocks: true };\n",
    );
    write(
        &root,
        "app/tools/jest.config.js",
        "module.exports = require('../../jest.base.js');\n",
    );
    write(
        &root,
        "app/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = invariants(&root.join("app"));
    assert_eq!(found, ["console-guard"], "{found:?}");
}

#[test]
fn a_package_root_dir_over_an_outside_shared_config_leaves_collection_known() {
    // `app/fixture` sets its own rootDir after a shared config above `app/`, and holds no
    // test: the gate collects nothing and is silent, as without the shared config.
    let root = project("fcs-dirname-outside-package-collects-nothing");
    write(
        &root,
        "jest.base.js",
        "module.exports = { rootDir: __dirname, restoreMocks: true };\n",
    );
    write(
        &root,
        "app/fixture/jest.config.js",
        "module.exports = Object.assign({}, require('../../jest.base.js'), { rootDir: __dirname });\n",
    );
    write(
        &root,
        "app/src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root.join("app"));
    assert_eq!(found, Vec::<Value>::new(), "{found:#?}");
}

#[test]
fn a_root_dir_setup_file_inside_node_modules_that_is_not_there_leaves_the_gate_decided() {
    // `<rootDir>/node_modules/regenerator-runtime/runtime` is a module of a dependency,
    // written without its extension as Jest allows. Not finding it says nothing about the
    // config's own setup file, which is read and guards nothing.
    let root = project("fcs-root-dir-node-modules");
    write(
        &root,
        "jest.config.js",
        "module.exports = {\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFiles: ['<rootDir>/node_modules/regenerator-runtime/runtime'],\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/test/setup.js'],\n\
         };\n",
    );
    write(&root, "test/setup.js", "// nothing guarded\n");
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = invariants(&root);
    assert_eq!(found, ["console-guard"], "{found:?}");
}

#[test]
fn a_relative_setup_file_inside_node_modules_that_is_not_there_leaves_the_gate_decided() {
    // The same dependency spelled from the config's directory, on a checkout where
    // dependencies are not installed.
    let root = project("fcs-relative-node-modules");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFiles: ['./node_modules/regenerator-runtime/runtime.js'] };\n",
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = invariants(&root);
    assert_eq!(found, ["console-guard", "restore-mocks"], "{found:?}");
}

#[test]
fn a_root_dir_setup_file_inside_node_modules_that_is_there_is_read() {
    // An installed module that guards the console still counts: only a missing one is
    // passed over.
    let root = project("fcs-root-dir-node-modules-installed");
    write(
        &root,
        "jest.config.js",
        "module.exports = {\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/node_modules/console-guard/setup.js'],\n\
         };\n",
    );
    write(&root, "node_modules/console-guard/setup.js", GUARDING_SETUP);
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = invariants(&root);
    assert_eq!(found, Vec::<String>::new(), "{found:?}");
}

#[test]
fn a_missing_root_dir_setup_file_in_a_directory_only_named_like_node_modules_is_undecided() {
    // Only a `node_modules` segment marks a dependency: `my_node_modules` is the project's own.
    let root = project("fcs-root-dir-like-node-modules");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFilesAfterEnv: ['<rootDir>/my_node_modules/setup.js'] };\n",
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide");
}

#[test]
fn a_missing_relative_setup_file_in_a_directory_only_named_like_node_modules_is_undecided() {
    let root = project("fcs-relative-like-node-modules");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFilesAfterEnv: ['./my_node_modules/setup.js'] };\n",
    );
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide");
}

#[test]
fn a_missing_setup_file_whose_node_modules_segment_is_walked_back_is_undecided() {
    // `node_modules/../jest.setup` is the project's own `jest.setup`, written without its
    // extension: the reader does not read it, and it is no dependency.
    for (name, spelling) in [
        (
            "fcs-node-modules-walked-back-root-dir",
            "<rootDir>/node_modules/../jest.setup",
        ),
        (
            "fcs-node-modules-walked-back-relative",
            "./node_modules/../jest.setup",
        ),
    ] {
        let root = project(name);
        write(
            &root,
            "jest.config.js",
            &format!("module.exports = {{ setupFilesAfterEnv: ['{spelling}'] }};\n"),
        );
        write(&root, "jest.setup.js", GUARDING_SETUP);
        write(
            &root,
            "src/a.test.js",
            "test('a', () => { expect(1).toBe(1); });\n",
        );
        let found = findings(&root);
        assert_eq!(found.len(), 1, "{spelling}: {found:#?}");
        assert_eq!(found[0]["outcome"], "could_not_decide", "{spelling}");
    }
}

/// A package whose Jest block is as given, with one test beside it, in a workspace root.
fn preset_project(name: &str, jest: &str) -> PathBuf {
    let root = project(name);
    write(
        &root,
        "package.json",
        r#"{ "private": true, "workspaces": ["packages/*"] }"#,
    );
    write(
        &root,
        "packages/app/package.json",
        &format!(r#"{{ "name": "@acme/app", "jest": {jest} }}"#),
    );
    write(
        &root,
        "packages/app/src/sum.test.js",
        "test('adds', () => { expect(1 + 2).toBe(3); });\n",
    );
    root
}

/// The one row of `root`, which is undecided at the app's manifest: what it names as unread
/// and the safeguards it leaves undecided.
fn undecided_on_preset(root: &Path) -> (String, String) {
    let found = findings(root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
    assert_eq!(found[0]["file"], "packages/app/package.json", "{found:#?}");
    let evidence = |key: &str| {
        found[0]["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["key"] == key)
            .map_or_else(String::new, |entry| {
                entry["value"].as_str().unwrap().to_owned()
            })
    };
    (evidence("unread"), evidence("undecided"))
}

#[test]
fn a_jest_preset_that_does_not_resolve_is_one_could_not_decide_row() {
    let root = preset_project("fcs-preset-missing", r#"{ "preset": "@acme/jest-preset" }"#);
    assert_eq!(
        undecided_on_preset(&root),
        (
            "preset '@acme/jest-preset' could not be resolved from packages/app/package.json"
                .to_owned(),
            "console-guard, restore-mocks".to_owned(),
        )
    );
}

/// Link `packages/jest-preset` into `node_modules` as `@acme/jest-preset`, with its
/// `jest-preset.js` as given and a `setup.js` that guards the console.
#[cfg(unix)]
fn link_workspace_preset(root: &Path, preset: &str) {
    write(
        root,
        "packages/jest-preset/package.json",
        r#"{ "name": "@acme/jest-preset", "version": "1.0.0" }"#,
    );
    write(root, "packages/jest-preset/jest-preset.js", preset);
    write(root, "packages/jest-preset/setup.js", THROWING_CONSOLE);
    std::fs::create_dir_all(root.join("node_modules/@acme")).unwrap();
    std::os::unix::fs::symlink(
        "../../packages/jest-preset",
        root.join("node_modules/@acme/jest-preset"),
    )
    .unwrap();
}

/// A setup file that fails a test on a logged error.
const THROWING_CONSOLE: &str = "beforeEach(() => {
  jest.spyOn(console, 'error').mockImplementation((...args) => {
    throw new Error('console.error: ' + args.join(' '));
  });
});
";

#[cfg(unix)]
#[test]
fn a_workspace_jest_preset_read_only_in_part_is_one_could_not_decide_row() {
    let root = preset_project("fcs-preset-partial", r#"{ "preset": "@acme/jest-preset" }"#);
    link_workspace_preset(
        &root,
        "module.exports = {\n  restoreMocks: true,\n  setupFilesAfterEnv: [setupFor('jsdom')],\n};\n",
    );
    assert_eq!(
        undecided_on_preset(&root),
        (
            "preset '@acme/jest-preset' (packages/jest-preset/jest-preset.js) was not read \
             whole: an entry of `setupFilesAfterEnv` that is not a string literal"
                .to_owned(),
            "console-guard, restore-mocks".to_owned(),
        )
    );
}

/// Install `@acme/jest-preset` under `node_modules`, with its `jest-preset.js` as given and a
/// `setup.js` beside it.
fn install_preset(root: &Path, preset: &str, setup: &str) {
    let dir = "node_modules/@acme/jest-preset";
    write(
        root,
        &format!("{dir}/package.json"),
        r#"{ "name": "@acme/jest-preset", "version": "1.0.0" }"#,
    );
    write(root, &format!("{dir}/jest-preset.js"), preset);
    write(root, &format!("{dir}/setup.js"), setup);
}

#[test]
fn an_installed_jest_preset_read_whole_that_guards_nothing_is_a_finding_at_the_config() {
    // The gap is the project's to fix, in its own config: never filed at an installed file.
    let root = preset_project(
        "fcs-preset-installed-gap",
        r#"{ "preset": "@acme/jest-preset" }"#,
    );
    install_preset(
        &root,
        "module.exports = { setupFilesAfterEnv: [require.resolve('./setup.js')] };\n",
        "beforeAll(() => { server.listen(); });\n",
    );
    let found = findings(&root);
    let at: Vec<(&str, &str)> = found
        .iter()
        .map(|row| {
            (
                row["file"].as_str().unwrap(),
                row["evidence"][0]["value"].as_str().unwrap(),
            )
        })
        .collect();
    let config = "packages/app/package.json";
    assert_eq!(
        at,
        [
            (config, "console-guard"),
            (config, "restore-mocks"),
            (config, "unhandled-request-error"),
        ],
        "{found:#?}"
    );
}

/// The issue's preset: both safeguards, the setup file through `require.resolve`.
const GUARDING_PRESET: &str = "module.exports = {
  testEnvironment: 'jsdom',
  restoreMocks: true,
  setupFilesAfterEnv: [require.resolve('./setup.js')],
};
";

#[cfg(unix)]
#[test]
fn a_setup_file_a_preset_lists_through_require_resolve_is_read() {
    let root = preset_project("fcs-preset-resolve", r#"{ "preset": "@acme/jest-preset" }"#);
    link_workspace_preset(&root, GUARDING_PRESET);
    let found = findings(&root);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn an_installed_jest_preset_read_whole_that_guards_is_silent() {
    let root = preset_project(
        "fcs-preset-installed-guards",
        r#"{ "preset": "@acme/jest-preset" }"#,
    );
    install_preset(&root, GUARDING_PRESET, THROWING_CONSOLE);
    let found = findings(&root);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_setup_file_a_preset_resolves_from_a_package_leaves_the_gate_undecided() {
    let root = preset_project(
        "fcs-preset-resolve-package",
        r#"{ "preset": "@acme/jest-preset" }"#,
    );
    install_preset(
        &root,
        "module.exports = { setupFiles: [require.resolve('@acme/polyfills/setup.js')] };\n",
        "",
    );
    assert_eq!(
        undecided_on_preset(&root).0,
        "preset '@acme/jest-preset' was not read whole: an entry of `setupFiles` that is not a \
         string literal"
    );
}

#[test]
fn a_safeguard_the_config_shows_stays_decided_beside_a_preset_that_does_not_resolve() {
    let root = preset_project(
        "fcs-preset-own-restore",
        r#"{ "preset": "@acme/jest-preset", "restoreMocks": true }"#,
    );
    assert_eq!(undecided_on_preset(&root).1, "console-guard");

    // With every safeguard shown by the config, the preset leaves nothing to decide.
    let root = preset_project(
        "fcs-preset-own-both",
        r#"{ "preset": "@acme/jest-preset", "restoreMocks": true, "setupFiles": ["./guard.js"] }"#,
    );
    write(&root, "packages/app/guard.js", THROWING_CONSOLE);
    let found = findings(&root);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_jest_preset_that_is_not_a_literal_leaves_the_gate_undecided() {
    let root = preset_project("fcs-preset-computed", r#"{ "displayName": "app" }"#);
    write(
        &root,
        "packages/app/package.json",
        r#"{ "name": "@acme/app" }"#,
    );
    write(
        &root,
        "packages/app/jest.config.js",
        "module.exports = { preset: process.env.CI ? 'a' : 'b' };\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
    assert_eq!(
        found[0]["evidence"][0]["value"],
        "`preset` is not a string literal"
    );
}

/// A project whose analysed directory is `app`, with a preset that sets both safeguards in
/// `shared.js` beside that directory.
fn project_beside_a_shared_preset(name: &str, preset: &str) -> PathBuf {
    let root = project(name);
    write(
        &root,
        "app/package.json",
        &format!(r#"{{ "name": "app", "jest": {{ "preset": "{preset}" }} }}"#),
    );
    write(
        &root,
        "app/sum.test.js",
        "test('adds', () => { expect(1 + 2).toBe(3); });\n",
    );
    write(
        &root,
        "shared.js",
        "export default { restoreMocks: true };\n",
    );
    root.join("app")
}

#[test]
fn an_installed_jest_preset_is_not_followed_out_of_the_analysed_directory() {
    let app = project_beside_a_shared_preset("fcs-preset-escapes", "@acme/jest-preset");
    install_preset(
        &app,
        "import shared from '../../../../shared.js';\nexport default shared;\n",
        "",
    );
    let found = findings(&app);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
    assert_eq!(
        found[0]["evidence"][0]["value"],
        "preset '@acme/jest-preset' was not read whole: preset '../../../../shared.js' \
         resolves outside the analysed directory"
    );
}

#[test]
fn a_jest_preset_outside_the_analysed_directory_leaves_the_gate_undecided() {
    let app = project_beside_a_shared_preset("fcs-preset-outside", "../shared.js");
    let found = findings(&app);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
    assert_eq!(
        found[0]["evidence"][0]["value"],
        "preset '../shared.js' resolves outside the analysed directory"
    );
}

#[test]
fn a_preset_named_in_an_inline_project_leaves_the_gate_undecided() {
    let root = preset_project(
        "fcs-preset-in-project",
        r#"{ "projects": [{ "displayName": "a", "preset": "ts-jest" }, { "preset": "ts-jest" }] }"#,
    );
    assert_eq!(
        undecided_on_preset(&root).0,
        "preset 'ts-jest' of a `projects` entry is not followed"
    );
}

#[test]
fn a_config_unread_for_two_reasons_names_both_and_lists_no_safeguard_as_decided() {
    // `rootDir` is not read, or the config's own setup file is not: then nothing the config
    // shows is decided either, and the row does not list what is left.
    for (name, key, cause) in [
        (
            "fcs-preset-and-opaque",
            "rootDir: somewhere()",
            "`rootDir` is not a static project-relative path",
        ),
        (
            "fcs-preset-and-unopened",
            "setupFiles: ['./generated.js']",
            "setup file './generated.js' was not read",
        ),
    ] {
        let root = project(name);
        write(
            &root,
            "jest.config.js",
            &format!("module.exports = {{ preset: '@acme/jest-preset', {key} }};\n"),
        );
        write(
            &root,
            "src/a.test.js",
            "test('a', () => { expect(1).toBe(1); });\n",
        );
        let found = findings(&root);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(
            found[0]["evidence"],
            serde_json::json!([{
                "key": "unread",
                "value": format!(
                    "{cause}; preset '@acme/jest-preset' could not be resolved from jest.config.js"
                ),
            }])
        );
    }
}

#[test]
fn a_setup_file_the_config_itself_lists_through_require_resolve_stays_unread() {
    // `require.resolve` is read in a preset's list only.
    let root = project("fcs-own-require-resolve");
    write(
        &root,
        "jest.config.js",
        "module.exports = { setupFiles: [require.resolve('./setup.js')] };\n",
    );
    write(&root, "setup.js", THROWING_CONSOLE);
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
}

#[test]
fn a_package_a_preset_lists_as_setup_is_passed_over() {
    // As in the config's own list: a spelling that may name a package that is not installed
    // does not say that the preset has a setup file nobody read.
    let root = preset_project(
        "fcs-preset-package-setup",
        r#"{ "preset": "@acme/jest-preset" }"#,
    );
    install_preset(
        &root,
        "module.exports = {
           setupFiles: ['jest-canvas-mock', '<rootDir>/node_modules/polyfill/runtime'],
           setupFilesAfterEnv: ['jest-extended/all'],
         };\n",
        "",
    );
    let found = findings(&root);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found.iter().all(|row| row["outcome"] == "finding"),
        "{found:#?}"
    );
}

#[test]
fn a_setup_file_beside_a_preset_at_the_root_is_read() {
    // `./setup.js` is the preset's own file, wherever the preset sits: at the root, or in a
    // directory whose name starts with a dot.
    for dir in ["", ".config/"] {
        let root = preset_project(
            "fcs-preset-at-root",
            &format!(r#"{{ "preset": "../../{dir}jest-preset.js" }}"#),
        );
        write(&root, &format!("{dir}jest-preset.js"), GUARDING_PRESET);
        assert_eq!(
            undecided_on_preset(&root),
            (
                format!(
                    "setup file './setup.js' that preset '../../{dir}jest-preset.js' lists was \
                     not read"
                ),
                "console-guard".to_owned(),
            )
        );
        write(&root, &format!("{dir}setup.js"), THROWING_CONSOLE);
        let found = findings(&root);
        assert!(found.is_empty(), "{dir}: {found:#?}");
    }
}

#[test]
fn a_jest_preset_whose_projects_are_objects_leaves_the_gate_undecided() {
    // Each entry sets up its own tests, and only what an entry collects is read.
    let root = preset_project(
        "fcs-preset-projects",
        r#"{ "preset": "@acme/jest-preset" }"#,
    );
    install_preset(
        &root,
        "module.exports = {
           projects: [{ restoreMocks: true, setupFiles: [require.resolve('./setup.js')] }],
         };\n",
        THROWING_CONSOLE,
    );
    assert_eq!(
        undecided_on_preset(&root),
        (
            "preset '@acme/jest-preset' was not read whole: what a `projects` entry sets up is \
             not followed"
                .to_owned(),
            "console-guard, restore-mocks".to_owned(),
        )
    );
}

#[test]
fn a_shared_config_that_is_imported_does_not_list_through_require_resolve() {
    // `module.exports = require('../shared/base.js')` is the config itself, not a `preset`:
    // an entry the reader does not read there leaves the gate undecided.
    let root = preset_project("fcs-imported-require-resolve", "{}");
    write(
        &root,
        "packages/app/package.json",
        r#"{ "name": "@acme/app" }"#,
    );
    write(
        &root,
        "packages/app/jest.config.js",
        "module.exports = require('../shared/base.js');\n",
    );
    write(
        &root,
        "packages/shared/base.js",
        "module.exports = { setupFilesAfterEnv: [require.resolve('./setup')] };\n",
    );
    write(&root, "packages/shared/setup.js", THROWING_CONSOLE);
    let found = findings(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["outcome"], "could_not_decide", "{found:#?}");
    assert_eq!(found[0]["file"], "packages/app/jest.config.js");
}

#[test]
fn a_root_dir_file_a_preset_lists_is_read_from_the_config_that_names_the_preset() {
    let root = preset_project(
        "fcs-preset-root-dir-file",
        r#"{ "preset": "@acme/jest-preset" }"#,
    );
    install_preset(
        &root,
        "module.exports = { restoreMocks: true, setupFiles: ['<rootDir>/guard.js'] };\n",
        "",
    );
    write(&root, "packages/app/guard.js", THROWING_CONSOLE);
    let found = findings(&root);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_config_under_a_path_the_ignore_file_lists_is_not_judged() {
    // The example of "Leaving paths out" in the README, on the project it describes.
    let root = project("fcs-ignore-file");
    write(
        &root,
        "jest.config.js",
        "module.exports = {\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['./jest.setup.js'],\n\
         };\n",
    );
    write(&root, "jest.setup.js", GUARDING_SETUP);
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    for nested in [
        "examples/basic",
        "integration-tests/cli",
        "packages/core/src/__fixtures__/sample-app",
    ] {
        write(
            &root,
            &format!("{nested}/jest.config.js"),
            "module.exports = { testEnvironment: 'node' };\n",
        );
        write(
            &root,
            &format!("{nested}/a.test.js"),
            "test('a', () => { expect(1).toBe(1); });\n",
        );
    }
    let before = findings(&root);
    assert_eq!(before.len(), 6, "two on each nested config: {before:#?}");

    write(
        &root,
        ".ignore",
        "examples/\nintegration-tests/\n**/__fixtures__/\n",
    );
    let after = findings(&root);
    assert_eq!(after, Vec::<Value>::new(), "{after:#?}");
}

/// A setup file that fails a test on a logged error, in a runner whose `mocks` global is given.
fn guarding_setup(mocks: &str) -> String {
    format!(
        "beforeEach(() => {{\n\
         \x20 {mocks}.spyOn(console, 'error').mockImplementation((...args) => {{\n\
         \x20   throw new Error(args.join(' '));\n\
         \x20 }});\n\
         }});\n"
    )
}

/// A project with the given runner config, a `guard.js` beside it that guards the console, and
/// one test.
fn spread_project(name: &str, config: &str, source: &str) -> PathBuf {
    let root = project(name);
    write(&root, config, source);
    let mocks = if config.starts_with("jest") {
        "jest"
    } else {
        "vi"
    };
    write(&root, "guard.js", &guarding_setup(mocks));
    write(
        &root,
        "src/a.test.js",
        "test('a', () => { expect(1).toBe(1); });\n",
    );
    root
}

#[test]
fn a_vitest_config_whose_safeguards_follow_the_spread_is_silent() {
    let root = spread_project(
        "fcs-spread-first",
        "vitest.config.ts",
        "import { defineConfig } from 'vitest/config';\n\
         const shared = { environment: 'jsdom' as const };\n\
         export default defineConfig({\n\
         \x20 test: { ...shared, restoreMocks: true, setupFiles: ['./guard.js'] },\n\
         });\n",
    );
    assert_eq!(findings(&root), Vec::<Value>::new());
}

/// The outcome of the one row of `root`, and the safeguards it leaves undecided.
fn undecided_safeguards(root: &Path) -> (String, String) {
    let found = findings(root);
    assert_eq!(found.len(), 1, "{found:#?}");
    let undecided = found[0]["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["key"] == "undecided")
        .map_or("", |entry| entry["value"].as_str().unwrap());
    (
        found[0]["outcome"].as_str().unwrap().to_owned(),
        undecided.to_owned(),
    )
}

/// A could-not-decide row that leaves exactly `safeguards` undecided.
fn undecided(safeguards: &str) -> (String, String) {
    ("could_not_decide".to_owned(), safeguards.to_owned())
}

#[test]
fn a_mock_reset_written_before_the_spread_is_undecided_and_the_row_names_it() {
    let root = spread_project(
        "fcs-spread-after-restore",
        "vitest.config.ts",
        "export default {\n\
         \x20 test: { restoreMocks: true, ...shared, setupFiles: ['./guard.js'] },\n\
         };\n",
    );
    assert_eq!(undecided_safeguards(&root), undecided("restore-mocks"));
}

#[test]
fn a_setup_file_listed_before_the_spread_is_undecided_and_the_row_names_what_it_guards() {
    for (name, config, source) in [
        (
            "fcs-spread-after-setup",
            "vitest.config.ts",
            "export default {\n\
             \x20 test: { setupFiles: ['./guard.js'], ...shared, restoreMocks: true },\n\
             };\n",
        ),
        (
            "fcs-spread-after-jest-setup",
            "jest.config.js",
            "module.exports = {\n\
             \x20 setupFilesAfterEnv: ['./guard.js'],\n\
             \x20 ...require('./base'),\n\
             \x20 restoreMocks: true,\n\
             };\n",
        ),
    ] {
        let root = spread_project(name, config, source);
        assert_eq!(
            undecided_safeguards(&root),
            undecided("console-guard"),
            "{config}"
        );
    }
}

#[test]
fn a_spread_written_after_the_test_object_may_replace_everything_in_it() {
    let root = spread_project(
        "fcs-spread-after-test",
        "vitest.config.ts",
        "export default {\n\
         \x20 test: { restoreMocks: true, setupFiles: ['./guard.js'] },\n\
         \x20 ...shared,\n\
         };\n",
    );
    assert_eq!(
        undecided_safeguards(&root),
        undecided("console-guard, restore-mocks")
    );
}

#[test]
fn a_later_merge_config_object_decides_what_an_earlier_spread_could_set() {
    let root = spread_project(
        "fcs-spread-merged-over",
        "vitest.config.ts",
        "import { mergeConfig } from 'vitest/config';\n\
         export default mergeConfig(\n\
         \x20 { test: { ...shared, setupFiles: ['./guard.js'] } },\n\
         \x20 { test: { restoreMocks: true } },\n\
         );\n",
    );
    assert_eq!(findings(&root), Vec::<Value>::new());
}

#[test]
fn a_spread_in_a_later_merge_config_object_may_replace_an_earlier_mock_reset() {
    // `mergeConfig` lets the later scalar win and concatenates the lists, so the setup file
    // of the first object stays whatever the second one spreads.
    for (name, later) in [
        ("fcs-spread-merged-test", "{ test: { ...shared } }"),
        ("fcs-spread-merged-top", "{ ...shared }"),
    ] {
        let root = spread_project(
            name,
            "vitest.config.ts",
            &format!(
                "import {{ mergeConfig }} from 'vitest/config';\n\
                 export default mergeConfig(\n\
                 \x20 {{ test: {{ restoreMocks: true, setupFiles: ['./guard.js'] }} }},\n\
                 \x20 {later},\n\
                 );\n"
            ),
        );
        assert_eq!(
            undecided_safeguards(&root),
            undecided("restore-mocks"),
            "{later}"
        );
    }
}

#[test]
fn a_root_dir_setup_file_is_undecided_while_a_spread_may_set_root_dir() {
    // Where `<rootDir>/guard.js` is hangs on `rootDir`, which the base config may set.
    let config = |keys: &str| {
        format!(
            "module.exports = {{\n\
             \x20 ...require('./base'),\n\
             \x20 {keys}\n\
             \x20 restoreMocks: true,\n\
             \x20 setupFilesAfterEnv: ['<rootDir>/guard.js'],\n\
             }};\n"
        )
    };
    let root = spread_project("fcs-spread-root-dir", "jest.config.js", &config(""));
    assert_eq!(undecided_safeguards(&root), undecided("console-guard"));

    let root = spread_project(
        "fcs-spread-own-root-dir",
        "jest.config.js",
        &config("rootDir: __dirname,"),
    );
    assert_eq!(findings(&root), Vec::<Value>::new());
}

#[test]
fn a_root_dir_the_package_writes_over_a_shared_spread_places_its_setup_file() {
    let root = spread_project(
        "fcs-spread-merged-root-dir",
        "jest.config.js",
        "module.exports = Object.assign({}, require('./config/base.js'), {\n\
         \x20 rootDir: __dirname,\n\
         });\n",
    );
    write(
        &root,
        "config/base.js",
        "module.exports = {\n\
         \x20 ...require('./common.js'),\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['<rootDir>/guard.js'],\n\
         };\n",
    );
    assert_eq!(findings(&root), Vec::<Value>::new());
}

#[test]
fn a_spread_in_a_shared_config_leaves_the_setup_files_before_it_undecided() {
    let root = spread_project(
        "fcs-spread-in-shared",
        "jest.config.js",
        "module.exports = require('./config/base.js');\n",
    );
    write(
        &root,
        "config/base.js",
        "module.exports = {\n\
         \x20 setupFilesAfterEnv: ['./guard.js'],\n\
         \x20 ...require('./common.js'),\n\
         \x20 restoreMocks: true,\n\
         };\n",
    );
    write(&root, "config/guard.js", &guarding_setup("jest"));
    assert_eq!(undecided_safeguards(&root), undecided("console-guard"));
}

#[test]
fn what_a_jest_preset_guards_holds_only_when_the_preset_follows_the_spread() {
    let config = |keys: &str| format!("module.exports = {{ {keys}, restoreMocks: true }};\n");
    let preset = "module.exports = { setupFilesAfterEnv: ['./guard.js'] };\n";

    let root = spread_project(
        "fcs-spread-before-preset",
        "jest.config.js",
        &config("...shared, preset: './preset/jest-preset.js'"),
    );
    write(&root, "preset/jest-preset.js", preset);
    write(&root, "preset/guard.js", &guarding_setup("jest"));
    assert_eq!(findings(&root), Vec::<Value>::new());

    let root = spread_project(
        "fcs-spread-after-preset",
        "jest.config.js",
        &config("preset: './preset/jest-preset.js', ...shared"),
    );
    write(&root, "preset/jest-preset.js", preset);
    write(&root, "preset/guard.js", &guarding_setup("jest"));
    assert_eq!(undecided_safeguards(&root), undecided("console-guard"));
}

#[test]
fn a_setup_file_beside_a_spread_that_is_not_read_leaves_the_gate_undecided() {
    // Without the spread each config is undecided on the file, so it is with it. The spread is
    // a cause only where a safeguard is not shown after it.
    for (name, keys, unread) in [
        (
            "fcs-spread-and-unopened",
            "...shared, restoreMocks: true, setupFiles: ['./guard.js', './gone.js']",
            "setup file './gone.js' was not read",
        ),
        (
            "fcs-spread-missing-and-unopened",
            "...shared, setupFiles: ['./guard.js', './gone.js']",
            "a spread (`...`) in the config object; setup file './gone.js' was not read",
        ),
    ] {
        let root = spread_project(
            name,
            "vitest.config.ts",
            &format!("export default {{ test: {{ {keys} }} }};\n"),
        );
        let found = findings(&root);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0]["outcome"], "could_not_decide");
        assert_eq!(
            found[0]["evidence"],
            serde_json::json!([{ "key": "unread", "value": unread }]),
        );
    }
}

#[test]
fn only_what_follows_the_last_of_several_spreads_is_decided() {
    for (name, keys, left) in [
        (
            "fcs-spreads-between",
            "...a, restoreMocks: true, ...b, setupFiles: ['./guard.js']",
            Some("restore-mocks"),
        ),
        (
            "fcs-spreads-before",
            "...a, ...b, restoreMocks: true, setupFiles: ['./guard.js']",
            None,
        ),
    ] {
        let root = spread_project(
            name,
            "vitest.config.ts",
            &format!("export default {{ ...base, test: {{ {keys} }} }};\n"),
        );
        match left {
            Some(left) => assert_eq!(undecided_safeguards(&root), undecided(left), "{keys}"),
            None => assert_eq!(findings(&root), Vec::<Value>::new(), "{keys}"),
        }
    }
}

#[test]
fn a_test_object_after_the_spread_shows_its_safeguards_and_leaves_the_others_undecided() {
    let root = spread_project(
        "fcs-spread-parent",
        "vitest.config.ts",
        "export default { ...shared, test: { restoreMocks: true } };\n",
    );
    assert_eq!(undecided_safeguards(&root), undecided("console-guard"));
}

#[test]
fn a_config_unread_for_more_than_its_spread_stays_undecided_as_a_whole() {
    for (name, keys) in [
        (
            "fcs-spread-then-other",
            "...shared, include: [glob()], restoreMocks: true, setupFiles: ['./guard.js']",
        ),
        (
            "fcs-other-then-merged-spread",
            "include: [glob()] } }, { test: { ...shared, restoreMocks: true, setupFiles: ['./guard.js']",
        ),
    ] {
        let root = spread_project(
            name,
            "vitest.config.ts",
            &format!("export default mergeConfig({{ test: {{ {keys} }} }});\n"),
        );
        assert_eq!(undecided_safeguards(&root), undecided(""), "{keys}");
    }
}

#[test]
fn a_spread_in_a_later_jest_object_may_replace_the_setup_files_and_the_preset_before_it() {
    // `Object.assign` keeps the last value of each key, so a list or a preset the spread
    // holds is the one Jest loads.
    for (name, earlier) in [
        (
            "fcs-spread-assigned-setup",
            "setupFilesAfterEnv: ['./guard.js']",
        ),
        (
            "fcs-spread-assigned-preset",
            "preset: './preset/jest-preset.js'",
        ),
    ] {
        let root = spread_project(
            name,
            "jest.config.js",
            &format!(
                "module.exports = Object.assign({{}}, {{ {earlier} }}, {{\n\
                 \x20 ...require('./base'),\n\
                 \x20 restoreMocks: true,\n\
                 }});\n"
            ),
        );
        write(
            &root,
            "preset/jest-preset.js",
            "module.exports = { setupFilesAfterEnv: ['./guard.js'] };\n",
        );
        write(&root, "preset/guard.js", &guarding_setup("jest"));
        assert_eq!(
            undecided_safeguards(&root),
            undecided("console-guard"),
            "{earlier}"
        );
    }
}

#[test]
fn a_spread_in_a_shared_config_merged_last_may_replace_what_the_config_writes() {
    for (name, config, source, shared, left) in [
        (
            "fcs-spread-shared-last",
            "vitest.config.js",
            "import shared from './shared.js';\n\
             export default mergeConfig(\n\
             \x20 { test: { restoreMocks: true, setupFiles: ['./guard.js'] } },\n\
             \x20 shared,\n\
             );\n",
            "export default { test: { ...common } };\n",
            "restore-mocks",
        ),
        (
            "fcs-spread-jest-shared-last",
            "jest.config.js",
            "module.exports = Object.assign(\n\
             \x20 { restoreMocks: true, setupFilesAfterEnv: ['./guard.js'] },\n\
             \x20 require('./shared.js'),\n\
             );\n",
            "module.exports = { ...common };\n",
            "console-guard, restore-mocks",
        ),
    ] {
        let root = spread_project(name, config, source);
        write(&root, "shared.js", shared);
        assert_eq!(undecided_safeguards(&root), undecided(left), "{config}");
    }
}

#[test]
fn a_preset_a_later_jest_object_names_is_the_one_an_earlier_spread_could_set() {
    let root = spread_project(
        "fcs-spread-assigned-over-preset",
        "jest.config.js",
        "module.exports = Object.assign({ ...require('./base') }, {\n\
         \x20 preset: './preset/jest-preset.js',\n\
         \x20 restoreMocks: true,\n\
         });\n",
    );
    write(
        &root,
        "preset/jest-preset.js",
        "module.exports = { setupFilesAfterEnv: ['./guard.js'] };\n",
    );
    write(&root, "preset/guard.js", &guarding_setup("jest"));
    assert_eq!(findings(&root), Vec::<Value>::new());
}

#[test]
fn a_spread_may_replace_one_jest_setup_list_while_the_object_writes_the_other() {
    let root = spread_project(
        "fcs-spread-assigned-one-list",
        "jest.config.js",
        "module.exports = Object.assign({ setupFiles: ['./throw.js'] }, {\n\
         \x20 ...require('./base'),\n\
         \x20 restoreMocks: true,\n\
         \x20 setupFilesAfterEnv: ['./matchers.js'],\n\
         });\n",
    );
    write(
        &root,
        "throw.js",
        "console.error = (message) => { throw new Error(message); };\n",
    );
    write(&root, "matchers.js", "expect.extend({});\n");
    assert_eq!(undecided_safeguards(&root), undecided("console-guard"));
}

#[test]
fn a_mock_server_started_before_the_spread_leaves_both_of_its_safeguards_undecided() {
    let root = spread_project(
        "fcs-spread-after-server",
        "vitest.config.ts",
        "export default {\n\
         \x20 test: { setupFiles: ['./server.js'], ...shared, restoreMocks: true },\n\
         };\n",
    );
    write(
        &root,
        "server.js",
        "import { setupServer } from 'msw/node';\n\
         const server = setupServer();\n\
         beforeAll(() => server.listen({ onUnhandledRequest: 'error' }));\n",
    );
    assert_eq!(
        undecided_safeguards(&root),
        undecided("unhandled-request-error, console-guard, global-server")
    );
}
