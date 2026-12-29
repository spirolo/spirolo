//! `spirolo check` on a project whose `tsconfig.json` cannot be loaded, as a checkout before
//! its install, or whose `package.json` cannot be read: which imports still resolve, which
//! stay unknown, and which rows say so.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use serde_json::Value;

#[path = "support/command.rs"]
mod command_support;
use command_support::spirolo;

/// A fresh project directory holding `files`, named after the test that asked for it.
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("resolution-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    for (path, contents) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, contents).unwrap();
    }
    root
}

/// What `check --all --format json` prints for `root`.
fn check(root: &PathBuf) -> Value {
    let output = spirolo()
        .args(["check", "--all", "--format", "json"])
        .arg(root)
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).expect("check prints JSON")
}

/// Where `file`'s import of `specifier` went: its `resolved` and `reason`.
fn import<'r>(
    report: &'r Value,
    file: &str,
    specifier: &str,
) -> (Option<&'r str>, Option<&'r str>) {
    let row = report["modules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|module| module["path"] == file)
        .and_then(|module| {
            module["imports"]
                .as_array()
                .unwrap()
                .iter()
                .find(|import| import["specifier"] == specifier)
        })
        .unwrap_or_else(|| panic!("{file} imports {specifier}"));
    (row["resolved"].as_str(), row["reason"].as_str())
}

const PACKAGE: (&str, &str) = (
    "package.json",
    r#"{ "name": "shop", "devDependencies": { "vitest": "^3.2.4", "@testing-library/react": "^16.3.0" } }"#,
);
const BANNER: (&str, &str) = (
    "src/Banner.tsx",
    "export const Banner = () => <p>Sale</p>;\n",
);

#[test]
fn a_relative_import_resolves_under_a_tsconfig_that_cannot_be_loaded() {
    let test = "import { it, expect } from 'vitest';\n\
                import { Banner } from './Banner';\n\
                it('is a component', () => { expect(Banner).toBeTypeOf('function'); });\n";
    for (name, tsconfig) in [
        (
            "missing-base",
            r#"{ "extends": "@tsconfig/vite-react/tsconfig.json", "include": ["src"] }"#,
        ),
        ("not-json", r#"{ "include": ["#),
    ] {
        let root = project(
            name,
            &[
                PACKAGE,
                ("tsconfig.json", tsconfig),
                BANNER,
                ("src/Banner.test.tsx", test),
            ],
        );
        let report = check(&root);
        assert_eq!(
            import(&report, "src/Banner.test.tsx", "./Banner"),
            (Some("src/Banner.tsx"), None),
            "{name}"
        );
    }
}

#[test]
fn a_tsconfig_without_its_base_that_lists_its_files_covers_no_other() {
    let test = "import { it, expect } from 'vitest';\n\
                import { Banner } from '@/Banner';\n\
                it('is a component', () => { expect(Banner).toBeTypeOf('function'); });\n";
    let root = project(
        "own-files",
        &[
            PACKAGE,
            (
                "tsconfig.json",
                r#"{ "extends": "@acme/tsconfig/react.json", "files": ["src/listed.test.ts"],
                     "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["./src/*"] } } }"#,
            ),
            BANNER,
            ("src/listed.test.ts", test),
            ("src/other.test.ts", test),
        ],
    );
    let report = check(&root);
    assert_eq!(
        import(&report, "src/listed.test.ts", "@/Banner"),
        (Some("src/Banner.tsx"), None)
    );
    assert_eq!(
        import(&report, "src/other.test.ts", "@/Banner"),
        (None, Some("unknown"))
    );
}

/// The code of every diagnostic in `report`.
fn codes(report: &Value) -> Vec<&str> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| diagnostic["code"].as_str().unwrap())
        .collect()
}

#[test]
fn the_options_a_tsconfig_can_still_read_apply_when_only_a_base_is_missing() {
    const MISSING: &str = "@tsconfig/vite-react/tsconfig.json";
    let own = format!(
        r#"{{
  // The base comes with the install.
  "extends": "{MISSING}",
  "compilerOptions": {{ "baseUrl": ".", "paths": {{ "@/*": ["./src/*"] }} }},
}}"#
    );
    let array = format!(r#"{{ "extends": ["./tsconfig.paths.json", "{MISSING}"] }}"#);
    let referenced = format!(
        r#"{{ "extends": "{MISSING}", "include": ["src"],
              "compilerOptions": {{ "baseUrl": ".", "paths": {{ "@/*": ["./src/*"] }} }} }}"#
    );
    let solution = format!(
        r#"{{ "extends": "{MISSING}", "files": [], "references": [{{ "path": "./tsconfig.app.json" }}] }}"#
    );
    let paths = r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["./src/*"] } } }"#;
    for (name, files) in [
        ("own-paths", vec![("tsconfig.json", own.as_str())]),
        (
            "other-base",
            vec![
                ("tsconfig.json", array.as_str()),
                ("tsconfig.paths.json", paths),
            ],
        ),
        (
            "referenced",
            vec![
                (
                    "tsconfig.json",
                    r#"{ "files": [], "references": [{ "path": "./tsconfig.app.json" }] }"#,
                ),
                ("tsconfig.app.json", referenced.as_str()),
            ],
        ),
        (
            "referencing",
            vec![
                ("tsconfig.json", solution.as_str()),
                ("tsconfig.app.json", paths),
            ],
        ),
    ] {
        let mut files = files;
        files.extend([
            PACKAGE,
            BANNER,
            (
                "src/Banner.test.tsx",
                "import { it, expect } from 'vitest';\n\
                 import { Banner } from '@/Banner';\n\
                 import { Banner as Same } from 'src/Banner';\n\
                 it('is a component', () => { expect(Banner).toBe(Same); });\n",
            ),
        ]);
        let report = check(&project(name, &files));
        for specifier in ["@/Banner", "src/Banner"] {
            assert_eq!(
                import(&report, "src/Banner.test.tsx", specifier),
                (Some("src/Banner.tsx"), None),
                "{name}: {specifier}"
            );
        }
        let codes = codes(&report);
        assert!(codes.contains(&"tsconfig_unloadable"), "{name}: {codes:?}");
        assert!(
            codes.contains(&"module_resolution_failed"),
            "{name}: {codes:?}"
        );
    }
}

#[test]
fn a_tsconfig_without_its_base_still_says_which_files_it_covers_and_where_they_live() {
    let imports = "import { it, expect } from 'vitest';\n\
                   import { Banner } from '@/Banner';\n\
                   it('is a component', () => { expect(Banner).toBeTypeOf('function'); });\n";
    let root = project(
        "own-scope",
        &[
            PACKAGE,
            (
                "tsconfig.json",
                r#"{ "extends": "@acme/tsconfig/react.json",
                     "include": ["src"], "exclude": ["src/legacy"],
                     "compilerOptions": { "allowJs": true, "rootDirs": ["src", "generated"],
                                          "baseUrl": ".", "paths": { "@/*": ["./src/*"] } } }"#,
            ),
            BANNER,
            ("generated/rows.ts", "export const rows = [];\n"),
            // Covered, a JavaScript file only through `allowJs`.
            (
                "src/Banner.test.js",
                &format!("import {{ rows }} from './rows';\n{imports}"),
            ),
            // Excluded, and not included: `paths` does not apply to either.
            ("src/legacy/Banner.test.ts", imports),
            ("scripts/Banner.test.ts", imports),
        ],
    );
    let report = check(&root);
    let banner = (Some("src/Banner.tsx"), None);
    assert_eq!(import(&report, "src/Banner.test.js", "@/Banner"), banner);
    assert_eq!(
        import(&report, "src/Banner.test.js", "./rows"),
        (Some("generated/rows.ts"), None)
    );
    for file in ["src/legacy/Banner.test.ts", "scripts/Banner.test.ts"] {
        assert_eq!(
            import(&report, file, "@/Banner"),
            (None, Some("unknown")),
            "{file}"
        );
    }
}

#[test]
fn an_import_only_the_missing_base_could_explain_stays_unknown() {
    let root = project(
        "hidden-alias",
        &[
            (
                "package.json",
                r#"{ "name": "shop", "devDependencies": { "vitest": "^3.2.4", "@testing-library/react": "^16.3.0", "@types/estree": "^1.0.8" } }"#,
            ),
            (
                "tsconfig.json",
                r#"{ "extends": "@acme/tsconfig/react.json", "include": ["src"] }"#,
            ),
            BANNER,
            // A sibling package's dependency says nothing about an import made here.
            (
                "packages/ui/package.json",
                r#"{ "name": "@shop/ui", "dependencies": { "clsx": "^2.1.1" } }"#,
            ),
            (
                "src/Banner.test.tsx",
                "import { readFileSync } from 'fs';\n\
                 import { clsx } from 'clsx';\n\
                 import { jest } from '@jest/globals';\n\
                 import { mock } from 'bun:test';\n\
                 import { getCollection } from 'astro:content';\n\
                 import type { Node } from 'estree';\n\
                 import { it, expect } from 'vitest';\n\
                 import { render } from '@testing-library/react/pure';\n\
                 import { Banner } from '@/Banner';\n\
                 import { rows } from './rows';\n\
                 it('renders', () => { expect(render(<Banner />)).toBeTruthy(); });\n",
            ),
        ],
    );
    let report = check(&root);
    let reason = |specifier| import(&report, "src/Banner.test.tsx", specifier);
    // The base may map `@/*`, or place `./rows` in one of its `rootDirs`.
    assert_eq!(reason("@/Banner"), (None, Some("unknown")));
    assert_eq!(reason("./rows"), (None, Some("unknown")));
    assert_eq!(reason("clsx"), (None, Some("unknown")));
    // The manifest declares these, so the install explains them.
    assert_eq!(reason("vitest"), (None, Some("unknown_package")));
    assert_eq!(
        reason("@testing-library/react/pure"),
        (None, Some("unknown_package"))
    );
    assert_eq!(reason("estree"), (None, Some("unknown_package")));
    assert_eq!(reason("fs"), (None, Some("builtin")));
    // A runner, a runtime or a bundler supplies these: no `paths` entry does.
    for specifier in ["@jest/globals", "bun:test", "astro:content"] {
        assert_eq!(
            reason(specifier),
            (None, Some("unknown_package")),
            "{specifier}"
        );
    }
}

#[cfg(unix)]
#[test]
fn the_root_dirs_of_a_symlinked_tsconfig_start_from_the_real_file() {
    let root = project(
        "symlinked",
        &[
            PACKAGE,
            (
                "config/web/tsconfig.json",
                r#"{ "extends": "@acme/tsconfig/react.json",
                     "compilerOptions": { "rootDirs": ["../../web/src", "../../web/generated"] } }"#,
            ),
            ("web/generated/rows.ts", "export const rows = [];\n"),
            (
                "web/src/rows.test.ts",
                "import { it, expect } from 'vitest';\n\
                 import { rows } from './rows';\n\
                 it('is empty', () => { expect(rows).toEqual([]); });\n",
            ),
        ],
    );
    std::os::unix::fs::symlink(
        "../config/web/tsconfig.json",
        root.join("web/tsconfig.json"),
    )
    .unwrap();
    assert_eq!(
        import(&check(&root), "web/src/rows.test.ts", "./rows"),
        (Some("web/generated/rows.ts"), None)
    );
}

#[test]
fn a_test_with_an_unknown_import_is_not_paired_with_the_helper_that_resolves() {
    let test = "import { it, expect } from 'vitest';\n\
                import { cart } from '@/cart';\n\
                import { item } from './factory';\n\
                it('holds an item', () => { expect(cart(item)).toHaveLength(1); });\n";
    let root = project(
        "pairing",
        &[
            PACKAGE,
            HIDDEN_BASE,
            ("src/factory.ts", "export const item = 1;\n"),
            (
                "src/cart.ts",
                "export const cart = (item: number) => [item];\n",
            ),
            ("src/cart.test.ts", test),
            // Nothing is named after this one, and what it tests may be behind the alias.
            ("src/basket.test.ts", test),
            // The module that resolves carries the test's own name.
            (
                "tests/factory.test.ts",
                "import { it, expect } from 'vitest';\n\
                 import { cart } from '@/cart';\n\
                 import { item } from '../src/factory';\n\
                 it('fits a cart', () => { expect(cart(item)).toHaveLength(1); });\n",
            ),
        ],
    );
    let report = check(&root);
    let pairs: Vec<(&str, &str)> = report["pairings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pairing| {
            (
                pairing["test_file"].as_str().unwrap(),
                pairing["source_module"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        [
            ("src/cart.test.ts", "src/cart.ts"),
            ("tests/factory.test.ts", "src/factory.ts"),
        ]
    );
}

const HIDDEN_BASE: (&str, &str) = (
    "tsconfig.json",
    r#"{ "extends": "@acme/tsconfig/react.json" }"#,
);

#[test]
fn the_runner_resolves_what_it_would_whatever_the_tsconfig() {
    let root = project(
        "runner",
        &[
            (
                "package.json",
                r#"{ "name": "shop", "devDependencies": { "jest": "^30.0.0" } }"#,
            ),
            HIDDEN_BASE,
            (
                "jest.config.json",
                r#"{ "moduleNameMapper": { "^@/(.*)$": "<rootDir>/src/$1" } }"#,
            ),
            BANNER,
            ("src/store.ios.ts", "export const store = 'ios';\n"),
            (
                "src/Banner.test.tsx",
                "import { Banner } from '@/Banner';\n\
                 import { store } from './store';\n\
                 it('is a component', () => { expect([Banner, store]).toHaveLength(2); });\n",
            ),
        ],
    );
    let report = check(&root);
    assert_eq!(
        import(&report, "src/Banner.test.tsx", "@/Banner"),
        (Some("src/Banner.tsx"), None)
    );
    assert_eq!(
        import(&report, "src/Banner.test.tsx", "./store"),
        (Some("src/store.ios.ts"), None)
    );
}

#[test]
fn a_base_can_hide_no_alias_from_a_tsconfig_that_states_base_url_and_paths() {
    // TypeScript replaces a base's `paths` and `baseUrl` with the config's own, so what these
    // two do not explain, the missing base cannot either.
    let test = "import { it, expect } from 'vitest';\n\
                import { rows } from '@/rows';\n\
                it('has rows', () => { expect(rows).toHaveLength(1); });\n";
    for (name, options, reason) in [
        (
            "both-stated",
            r#"{ "baseUrl": ".", "paths": { "@/*": ["./src/*"] } }"#,
            "unknown_package",
        ),
        ("only-base-url", r#"{ "baseUrl": "." }"#, "unknown"),
        (
            "only-paths",
            r#"{ "paths": { "@/*": ["./src/*"] } }"#,
            "unknown",
        ),
    ] {
        let tsconfig = format!(
            r#"{{ "extends": "@acme/tsconfig/react.json", "compilerOptions": {options} }}"#
        );
        let root = project(
            name,
            &[
                PACKAGE,
                ("tsconfig.json", &tsconfig),
                ("src/rows.test.ts", test),
            ],
        );
        assert_eq!(
            import(&check(&root), "src/rows.test.ts", "@/rows"),
            (None, Some(reason)),
            "{name}"
        );
    }
    // A later base replaces what an earlier one states, so here the missing one may.
    let root = project(
        "stated-by-a-base",
        &[
            PACKAGE,
            (
                "tsconfig.json",
                r#"{ "extends": ["./tsconfig.paths.json", "@acme/tsconfig/react.json"] }"#,
            ),
            (
                "tsconfig.paths.json",
                r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["./src/*"] } } }"#,
            ),
            ("src/rows.test.ts", test),
        ],
    );
    assert_eq!(
        import(&check(&root), "src/rows.test.ts", "@/rows"),
        (None, Some("unknown"))
    );
}

#[test]
fn a_workspace_package_the_missing_base_may_map_stays_unknown() {
    // `@shop/ui` is declared and its entry is not built: a `paths` entry of the base may point
    // at its source.
    let root = project(
        "workspace-package",
        &[
            (
                "package.json",
                r#"{ "name": "shop", "workspaces": ["packages/*"], "devDependencies": { "vitest": "^3.2.4" }, "dependencies": { "@shop/ui": "workspace:*" } }"#,
            ),
            HIDDEN_BASE,
            (
                "packages/ui/package.json",
                r#"{ "name": "@shop/ui", "main": "./dist/index.js" }"#,
            ),
            ("packages/ui/src/index.ts", "export const kit = 1;\n"),
            (
                "src/kit.test.ts",
                "import { it, expect } from 'vitest';\n\
                 import { kit } from '@shop/ui';\n\
                 it('is one', () => { expect(kit).toBe(1); });\n",
            ),
        ],
    );
    assert_eq!(
        import(&check(&root), "src/kit.test.ts", "@shop/ui"),
        (None, Some("unknown"))
    );
}

/// Each row of `rule` as its file, its outcome and whether it is marked unreliable. The
/// evidence entry and the message's suffix come together or not at all.
fn rows(report: &Value, rule: &str) -> Vec<(String, String, bool)> {
    let mut rows: Vec<(String, String, bool)> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["rule"] == rule)
        .map(|finding| {
            let entry = finding["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .any(|evidence| evidence["key"] == "unreliable");
            let suffix = finding["message"]
                .as_str()
                .unwrap()
                .ends_with(" (unreliable: module resolution failed)");
            assert_eq!(entry, suffix, "{finding}");
            (
                finding["file"].as_str().unwrap().to_owned(),
                finding["outcome"].as_str().unwrap().to_owned(),
                entry,
            )
        })
        .collect();
    rows.sort();
    rows
}

/// `(file, outcome, marked)`, as [`rows`] gives them.
fn row(file: &str, outcome: &str, marked: bool) -> (String, String, bool) {
    (file.to_owned(), outcome.to_owned(), marked)
}

/// A test that only asserts an absence, under `imports`.
fn absence(imports: &str) -> String {
    format!(
        "import {{ render, screen }} from '@testing-library/react';\n\
         import {{ it, expect }} from 'vitest';\n\
         {imports}\n\
         it('shows no price', () => {{\n\
         \x20 render(<Banner />);\n\
         \x20 expect(screen.queryByText('price')).not.toBeInTheDocument();\n\
         }});\n"
    )
}

#[test]
fn an_absence_anchor_row_is_unreliable_only_when_its_own_file_has_an_unknown_import() {
    let root = project(
        "marks-absence",
        &[
            PACKAGE,
            HIDDEN_BASE,
            BANNER,
            (
                "src/Known.test.tsx",
                &absence("import { Banner } from './Banner';"),
            ),
            (
                "src/Unknown.test.tsx",
                &absence("import { Banner } from '@/Banner';"),
            ),
        ],
    );
    assert_eq!(
        rows(&check(&root), "absence-anchor"),
        [
            row("src/Known.test.tsx", "finding", false),
            row("src/Unknown.test.tsx", "finding", true),
        ]
    );
}

/// A Vitest test under `import`.
fn adds(import: &str) -> String {
    format!(
        "import {{ it, expect }} from 'vitest';\n{import}\nit('adds', () => {{ expect(1).toBe(1); }});\n"
    )
}

/// A Vitest config that collects the tests under `src/` alone.
const SRC_TESTS: (&str, &str) = (
    "vitest.config.ts",
    "import { defineConfig } from 'vitest/config';\n\
     export default defineConfig({ test: { include: ['src/**/*.test.ts'] } });\n",
);

#[test]
fn an_orphan_test_row_is_unreliable_only_when_its_import_stayed_unknown() {
    let root = project(
        "marks-orphan",
        &[
            PACKAGE,
            HIDDEN_BASE,
            SRC_TESTS,
            // Not a project import for sure, so no row at all.
            ("src/alias.test.ts", &adds("import { a } from '@/a';")),
            ("src/gone.test.ts", &adds("import { b } from './b';")),
            // Its own config loads, so its import is missing, not unknown.
            ("src/own/tsconfig.json", "{}"),
            ("src/own/gone.test.ts", &adds("import { b } from './b';")),
            // Only the build is missing here, though another file leaves the same specifier
            // unknown.
            ("src/kit/tsconfig.json", "{}"),
            (
                "src/kit/package.json",
                r#"{ "name": "@shop/kit", "main": "./dist/index.js" }"#,
            ),
            (
                "src/kit/test/built.test.ts",
                &adds("import { kit } from '../dist/index';"),
            ),
            (
                "src/deep/same.test.ts",
                &adds("import { kit } from '../dist/index';"),
            ),
        ],
    );
    assert_eq!(
        rows(&check(&root), "orphan-test"),
        [
            row("src/deep/same.test.ts", "could_not_decide", true),
            row("src/gone.test.ts", "could_not_decide", true),
            row("src/kit/test/built.test.ts", "could_not_decide", false),
            row("src/own/gone.test.ts", "finding", false),
        ]
    );
}

#[test]
fn a_never_collected_row_is_unreliable_only_when_a_collected_test_may_import_the_file() {
    // `contract.spec.ts` runs when a collected test imports it. That test holds no case of its
    // own, and the runner loads it all the same.
    for (name, import, marked) in [
        ("hole", "import { contract } from '@/contract.spec';", true),
        ("deep", "import { contract } from './suites';", true),
        ("followed", "import { contract } from './contract';", false),
    ] {
        let root = project(
            &format!("marks-never-{name}"),
            &[
                PACKAGE,
                HIDDEN_BASE,
                SRC_TESTS,
                ("src/a.test.ts", &format!("{import}\ncontract('a');\n")),
                ("src/contract.ts", "export const contract = () => {};\n"),
                (
                    "src/suites.ts",
                    "export { contract } from '@/contract.spec';\n",
                ),
                ("src/contract.spec.ts", &adds("")),
            ],
        );
        assert_eq!(
            rows(&check(&root), "orphan-test"),
            [row("src/contract.spec.ts", "finding", marked)],
            "{name}"
        );
    }
}

#[test]
fn an_unused_mock_row_is_unreliable_only_when_an_unknown_import_left_it_undecided() {
    // `./mailer` is mocked and nothing the model could follow imports it.
    let test = |imports: &str| {
        format!(
            "import {{ it, expect, vi }} from 'vitest';\n{imports}\n\
             vi.mock('./mailer');\n\
             it('adds', () => {{ expect(1).toBe(1); }});\n"
        )
    };
    let root = project(
        "marks-mock",
        &[
            PACKAGE,
            HIDDEN_BASE,
            ("src/mailer.ts", "export const send = () => {};\n"),
            ("src/plain.ts", "export const plain = 1;\n"),
            (
                "src/deep.ts",
                "import { x } from '@/x';\nexport const deep = x;\n",
            ),
            // What leaves this one undecided is `vitest`, which the install brings whatever
            // the tsconfig says.
            (
                "src/package.test.ts",
                &test("import { plain } from './plain';"),
            ),
            ("src/deep.test.ts", &test("import { deep } from './deep';")),
            // The mocked module itself is the unknown one.
            (
                "src/target.test.ts",
                "import { it, expect, vi } from 'vitest';\n\
                 import { plain } from './plain';\n\
                 vi.mock('@/mailer');\n\
                 it('adds', () => { expect(plain).toBe(1); });\n",
            ),
        ],
    );
    assert_eq!(
        rows(&check(&root), "unused-mock"),
        [
            row("src/deep.test.ts", "could_not_decide", true),
            row("src/package.test.ts", "could_not_decide", false),
            row("src/target.test.ts", "could_not_decide", true),
        ]
    );
}

#[test]
fn an_untested_hotspot_row_is_unreliable_only_when_a_test_reaches_an_unknown_import() {
    let hot = "export function price(n: number) {\n\
               \x20 if (n > 10) return n * 2;\n\
               \x20 return n > 5 ? n : 0;\n\
               }\n";
    let test = "import { it, expect } from 'vitest';\n\
                import { cart } from './cart';\n\
                it('is empty', () => { expect(cart).toEqual([]); });\n";
    for (name, cart, marked) in [
        // No test's closure has a hole: `price.ts` is not reached, install or no install.
        ("followed", "export const cart = [];\n", false),
        // `cart.ts` imports what may be `price.ts` under the base's alias.
        (
            "hole",
            "import { price } from '@/price';\nexport const cart = [].map(price);\n",
            true,
        ),
    ] {
        let root = project(
            &format!("marks-hotspot-{name}"),
            &[
                PACKAGE,
                HIDDEN_BASE,
                ("src/price.ts", hot),
                ("src/cart.ts", cart),
                ("src/cart.test.ts", test),
                // No test reaches this one, so its hole weakens nothing.
                (
                    "src/page.ts",
                    "import { a } from '@/a';\nexport const page = a;\n",
                ),
            ],
        );
        let rows = rows(&check(&root), "untested-hotspot");
        assert!(
            rows.contains(&row("src/price.ts", "finding", marked)),
            "{name}: {rows:?}"
        );
    }
}

#[test]
fn only_rows_under_the_config_that_failed_are_unreliable() {
    let hot = "export function price(n: number) {\n\
               \x20 if (n > 10) return n * 2;\n\
               \x20 return n > 5 ? n : 0;\n\
               }\n";
    let root = project(
        "marks-scope",
        &[
            PACKAGE,
            ("src/price.ts", hot),
            ("archive/tsconfig.json", HIDDEN_BASE.1),
            ("archive/src/price.ts", hot),
            ("archive/src/a.test.ts", &adds("import { a } from '@/a';")),
        ],
    );
    assert_eq!(
        rows(&check(&root), "untested-hotspot"),
        [
            row("archive/src/price.ts", "finding", true),
            row("src/price.ts", "finding", false),
        ]
    );
}

/// A `package.json` a merge left half written.
const BROKEN: &str = r#"{ "name": "shop", "#;

#[test]
fn a_relative_import_resolves_when_a_package_json_cannot_be_read() {
    let test =
        adds("import { vi } from 'vitest';\nimport { sum } from './sum.js';\nvi.mock('./sum.js');");
    let sum = (
        "src/sum.js",
        "export const sum = (left, right) => left + right;\n",
    );
    let tsconfig = ("tsconfig.json", r#"{ "extends": "@acme/tsconfig" }"#);
    for (name, files) in [
        ("manifest-root", vec![("package.json", BROKEN)]),
        ("manifest-empty", vec![("package.json", "")]),
        (
            "manifest-nested",
            vec![PACKAGE, ("src/package.json", BROKEN)],
        ),
        (
            "manifest-and-base",
            vec![("package.json", BROKEN), tsconfig],
        ),
        (
            "manifest-and-tsconfig",
            vec![("package.json", BROKEN), ("tsconfig.json", "{ ")],
        ),
    ] {
        let mut files = files;
        files.extend([sum, ("src/sum.test.js", test.as_str())]);
        let report = check(&project(name, &files));
        assert!(codes(&report).contains(&"manifest_invalid"), "{name}");
        assert!(!codes(&report).contains(&"unresolved_mock"), "{name}");
        assert_eq!(
            import(&report, "src/sum.test.js", "./sum.js"),
            (Some("src/sum.js"), None),
            "{name}"
        );
        assert_eq!(rows(&report, "orphan-test"), [], "{name}");
    }
}

#[test]
fn a_directory_whose_package_json_cannot_be_read_stays_unknown() {
    let index = ("src/kit/index.ts", "export const kit = 1;\n");
    let own = ("src/kit/package.json", BROKEN);
    let root_dirs = (
        "tsconfig.json",
        r#"{ "compilerOptions": { "rootDirs": ["src", "generated"] } }"#,
    );
    for (name, specifier, files) in [
        ("entry", "./kit", vec![PACKAGE, own, index]),
        ("entry-no-index", "./kit", vec![PACKAGE, own]),
        (
            "entry-and-base",
            "./kit",
            vec![PACKAGE, HIDDEN_BASE, own, index],
        ),
        (
            "entry-and-root",
            "./kit",
            vec![("package.json", BROKEN), own, index],
        ),
        ("entry-query", "./kit?raw", vec![PACKAGE, own, index]),
        (
            "entry-root-dirs",
            "./kit",
            vec![
                PACKAGE,
                root_dirs,
                ("generated/kit/package.json", BROKEN),
                ("generated/kit/index.ts", "export const kit = 1;\n"),
            ],
        ),
        // The manifest above, not the directory's own, says what the build makes.
        (
            "entry-unbuilt",
            "../dist",
            vec![("package.json", BROKEN), ("dist/.gitkeep", "")],
        ),
    ] {
        let test = adds(&format!("import {{ kit }} from '{specifier}';"));
        let mut files = files;
        files.push(("src/kit.test.ts", test.as_str()));
        let report = check(&project(name, &files));
        // Its `main` may name any file, or the build may fill it.
        assert_eq!(
            import(&report, "src/kit.test.ts", specifier),
            (None, Some("unknown")),
            "{name}"
        );
        assert_eq!(
            orphan_explain(&report),
            format!(
                "src/kit.test.ts imports {specifier}, a directory, and the package.json that \
                 applies to it is not valid JSON, so which file the import loads is not known. \
                 Fix that package.json and run again."
            ),
            "{name}"
        );
    }
}

#[test]
fn an_alias_of_a_directory_whose_package_json_cannot_be_read_stays_unresolved() {
    let root = project(
        "entry-alias",
        &[
            PACKAGE,
            (
                "tsconfig.json",
                r#"{ "extends": "@acme/tsconfig", "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["src/*"] } } }"#,
            ),
            ("src/kit/package.json", BROKEN),
            ("src/kit/index.ts", "export const kit = 1;\n"),
            ("src/kit.test.ts", &adds("import { kit } from '@/kit';")),
        ],
    );
    assert_eq!(
        import(&check(&root), "src/kit.test.ts", "@/kit"),
        (None, Some("unknown_package"))
    );
}

#[cfg(unix)]
#[test]
fn a_linked_index_is_not_the_entry_a_package_json_that_cannot_be_read_names() {
    let root = project(
        "entry-link",
        &[
            PACKAGE,
            ("src/kit/package.json", BROKEN),
            ("src/other.js", "export const kit = 1;\n"),
            ("src/kit.test.js", &adds("import { kit } from './kit';")),
        ],
    );
    std::os::unix::fs::symlink("../other.js", root.join("src/kit/index.js")).unwrap();
    assert_eq!(
        import(&check(&root), "src/kit.test.js", "./kit"),
        (None, Some("unknown"))
    );
}

#[test]
fn a_module_beside_a_directory_whose_package_json_cannot_be_read_resolves() {
    let root = project(
        "manifest-beside",
        &[
            ("package.json", BROKEN),
            ("src/kit/package.json", BROKEN),
            ("src/kit.js", "export const kit = 1;\n"),
            (
                "src/all.test.js",
                &adds("import { kit } from './kit';\nimport { gone } from './gone.js';"),
            ),
        ],
    );
    let report = check(&root);
    let import = |specifier| import(&report, "src/all.test.js", specifier);
    assert_eq!(import("./kit"), (Some("src/kit.js"), None));
    assert_eq!(import("./gone.js"), (None, Some("missing")));
}

/// The explain of the only `orphan-test` row of `report`.
fn orphan_explain(report: &Value) -> &str {
    let rows: Vec<&Value> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["rule"] == "orphan-test")
        .collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["outcome"], "could_not_decide");
    rows[0]["explain"].as_str().unwrap()
}

#[test]
fn an_undecided_orphan_test_row_names_the_file_that_left_it_undecided() {
    let kit = adds("import { kit } from './kit';");
    let gone = adds("import { gone } from './gone';");
    let directory = "src/a.test.js imports ./kit, a directory, and the package.json that applies \
                     to it is not valid JSON, so which file the import loads is not known. Fix \
                     that package.json and run again.";
    let nothing = "src/a.test.js imports ./gone, and no file is at that path, but the resolver \
                   could not load the tsconfig that applies to it (see the tsconfig_unloadable \
                   diagnostic), whose rootDirs may place the module elsewhere. Install the \
                   dependencies the config extends and run again.";
    let at_fault = "src/a.test.js imports ./gone, and no file is at that path, but the resolver \
                    could not load the tsconfig that applies to it (syntax error in tsconfig.json \
                    at line 1), whose rootDirs may place the module elsewhere. Correct or create \
                    the file named and run again.";
    for (name, test, config, expected) in [
        ("cause-manifest", &kit, PACKAGE, directory),
        // The tsconfig fails too, but it is not what hides the module.
        ("cause-both", &kit, HIDDEN_BASE, directory),
        ("cause-tsconfig", &gone, HIDDEN_BASE, nothing),
        ("cause-syntax", &gone, ("tsconfig.json", "{ "), at_fault),
    ] {
        let root = project(
            name,
            &[
                config,
                ("src/kit/package.json", BROKEN),
                ("src/kit/index.js", "export const kit = 1;\n"),
                ("src/a.test.js", test),
            ],
        );
        assert_eq!(orphan_explain(&check(&root)), expected, "{name}");
    }
}

/// The message of the only diagnostic of `report` whose code is `code`.
fn message<'r>(report: &'r Value, code: &str) -> &'r str {
    let messages: Vec<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["code"] == code)
        .map(|diagnostic| diagnostic["message"].as_str().unwrap())
        .collect();
    assert_eq!(messages.len(), 1, "{code}: {messages:?}");
    messages[0]
}

/// The reason the only `tsconfig_unloadable` diagnostic gives for `config`.
fn unloadable_reason<'r>(report: &'r Value, config: &str) -> &'r str {
    let message = message(report, "tsconfig_unloadable");
    message
        .strip_prefix(&format!("cannot load {config} ("))
        .and_then(|rest| {
            rest.strip_suffix(
                "); an import under it that does not resolve is left unknown, not missing",
            )
        })
        .unwrap_or_else(|| panic!("{message}"))
}

#[test]
fn a_syntax_error_in_a_tsconfig_is_reported_with_its_file_and_line() {
    let root = project(
        "syntax-error",
        &[
            PACKAGE,
            (
                "tsconfig.json",
                "{\n  // The comma is missing.\n  \"include\": [\"src\"]\n  \"files\": []\n}\n",
            ),
            ("src/a.test.js", &adds("import { gone } from './gone';")),
        ],
    );
    assert_eq!(
        unloadable_reason(&check(&root), "tsconfig.json"),
        "syntax error in tsconfig.json at line 4"
    );
}

#[test]
fn the_line_of_a_syntax_error_is_the_one_an_editor_shows() {
    let test = adds("import { gone } from './gone';");
    for (name, tsconfig, line) in [
        (
            "line-after-block-comment",
            "{\n  /* One.\n     Two. */\n  \"include\": [\"src\"]\n  \"files\": []\n}\n",
            5,
        ),
        (
            "line-of-block-comment-end",
            "{\n  \"include\": [\"src/*\"] /* One.\n  Two. */ \"files\": []\n}\n",
            3,
        ),
        (
            "line-of-open-string",
            "{\n  \"include\": [\"src],\n  \"files\": []\n}\n",
            2,
        ),
    ] {
        let root = project(
            name,
            &[
                PACKAGE,
                ("tsconfig.json", tsconfig),
                ("src/a.test.js", &test),
            ],
        );
        assert_eq!(
            unloadable_reason(&check(&root), "tsconfig.json"),
            format!("syntax error in tsconfig.json at line {line}"),
            "{name}"
        );
    }
}

#[test]
fn a_tsconfig_with_a_key_or_value_no_tsconfig_has_is_not_a_syntax_error() {
    let test = adds("import { gone } from './gone';");
    for (name, tsconfig) in [
        ("wrong-extends", "{\n  \"extends\": 5\n}\n"),
        ("wrong-options", "{\n  \"compilerOptions\": []\n}\n"),
        ("wrong-document", "5\n"),
        ("wrong-duplicate", "{ \"files\": [], \"files\": [] }\n"),
    ] {
        let root = project(
            name,
            &[
                PACKAGE,
                ("tsconfig.json", tsconfig),
                ("src/a.test.js", &test),
            ],
        );
        assert_eq!(
            unloadable_reason(&check(&root), "tsconfig.json"),
            "invalid key or value in tsconfig.json",
            "{name}"
        );
    }
}

#[test]
fn an_unloadable_tsconfig_names_the_file_of_the_project_at_fault() {
    let extends = |base: &str| format!(r#"{{ "extends": "{base}" }}"#);
    let test = adds("import { gone } from './gone';");
    for (name, config, base, reason) in [
        (
            "fault-base",
            extends("./config/base.json"),
            "{\n  \"files\": [\n",
            "syntax error in config/base.json at line 2",
        ),
        (
            "fault-missing-base",
            extends("./.svelte-kit/tsconfig.json"),
            "{}",
            ".svelte-kit/tsconfig.json does not exist",
        ),
        (
            "fault-missing-reference",
            r#"{ "files": [], "references": [{ "path": "./tsconfig.app.json" }] }"#.to_owned(),
            "{}",
            "tsconfig.app.json does not exist",
        ),
        (
            "fault-subpath-import",
            extends("#config"),
            "{}",
            "#config does not resolve",
        ),
        (
            "fault-circular",
            extends("./config/base.json"),
            r#"{ "extends": "../tsconfig.json" }"#,
            "circular extends: tsconfig.json -> config/base.json -> tsconfig.json",
        ),
        (
            "fault-self-reference",
            r#"{ "references": [{ "path": "./tsconfig.json" }] }"#.to_owned(),
            "{}",
            "tsconfig.json references itself",
        ),
    ] {
        let root = project(
            name,
            &[
                PACKAGE,
                ("tsconfig.json", &config),
                ("config/base.json", base),
                ("src/a.test.js", &test),
            ],
        );
        assert_eq!(
            unloadable_reason(&check(&root), "tsconfig.json"),
            reason,
            "{name}"
        );
    }
}

#[test]
fn a_directory_a_tsconfig_names_is_not_said_to_be_missing() {
    let test = adds("import { gone } from './gone';");
    for (name, tsconfig) in [
        ("directory-extends", r#"{ "extends": "./lib" }"#),
        (
            "directory-reference",
            r#"{ "files": [], "references": [{ "path": "./lib" }] }"#,
        ),
    ] {
        let root = project(
            name,
            &[
                PACKAGE,
                ("tsconfig.json", tsconfig),
                ("lib/a.js", ""),
                ("src/a.test.js", &test),
            ],
        );
        assert_eq!(
            unloadable_reason(&check(&root), "tsconfig.json"),
            "lib/tsconfig.json does not exist",
            "{name}"
        );
    }
}

/// The likely cause and the fix that the `module_resolution_failed` diagnostic gives.
fn advice(report: &Value) -> (&str, &str) {
    let clauses: Vec<&str> = message(report, "module_resolution_failed")
        .split("; ")
        .collect();
    (
        clauses[1].strip_prefix("likely cause: ").unwrap(),
        clauses[2].strip_prefix("fix: ").unwrap(),
    )
}

#[test]
fn a_tsconfig_at_fault_itself_gets_no_advice_to_install() {
    for (name, installed) in [("advice-bare", false), ("advice-installed", true)] {
        let mut files = vec![
            PACKAGE,
            ("tsconfig.json", "{ "),
            ("src/a.test.js", "import './gone';\n"),
        ];
        if installed {
            files.push(("node_modules/vitest/package.json", "{}"));
        }
        assert_eq!(
            advice(&check(&project(name, &files))),
            (
                "syntax error in tsconfig.json at line 1",
                "correct or create the file named, then rerun"
            ),
            "{name}"
        );
    }
}

#[test]
fn a_tsconfig_that_misses_a_package_gets_the_advice_to_install() {
    let bare = r#"{ "extends": "gts/tsconfig-google.json" }"#;
    let path = r#"{ "extends": "./node_modules/gts/tsconfig-google.json" }"#;
    let uninstalled = (
        "dependencies are not installed (package.json declares them, there is no node_modules)",
        "install dependencies, e.g. `npm ci`, then rerun",
    );
    let incomplete = (
        "a tsconfig extends a package that is not installed",
        "install the package the tsconfig extends or correct the path, then rerun",
    );
    for (name, tsconfig, installed, expected) in [
        ("package-bare", bare, false, uninstalled),
        ("package-path", path, false, uninstalled),
        ("package-bare-installed", bare, true, incomplete),
        ("package-path-installed", path, true, incomplete),
    ] {
        let mut files = vec![
            PACKAGE,
            ("tsconfig.json", tsconfig),
            ("src/a.test.js", "import './gone';\n"),
        ];
        if installed {
            files.push(("node_modules/vitest/package.json", "{}"));
        }
        assert_eq!(advice(&check(&project(name, &files))), expected, "{name}");
    }
}

#[test]
fn a_file_that_an_installed_package_does_not_have_gets_no_advice_to_install() {
    for (name, base, installed, cause) in [
        (
            "installed-bare",
            "gts/gone.json",
            "node_modules/gts/package.json",
            "gts/gone.json does not resolve",
        ),
        (
            "installed-scoped",
            "@tsconfig/node20/gone.json",
            "node_modules/@tsconfig/node20/package.json",
            "@tsconfig/node20/gone.json does not resolve",
        ),
        // Another package of the scope is not the one it extends.
        (
            "installed-other",
            "@tsconfig/node20/gone.json",
            "node_modules/@tsconfig/node18/package.json",
            "a tsconfig extends a package that is not installed",
        ),
        (
            "installed-path",
            "./node_modules/gts/gone.json",
            "node_modules/gts/package.json",
            "node_modules/gts/gone.json does not exist",
        ),
    ] {
        let tsconfig = format!(r#"{{ "extends": "{base}" }}"#);
        let root = project(
            name,
            &[
                PACKAGE,
                ("tsconfig.json", &tsconfig),
                (installed, "{}"),
                ("src/a.test.js", "import './gone';\n"),
            ],
        );
        assert_eq!(advice(&check(&root)).0, cause, "{name}");
    }
}

#[test]
fn each_cause_is_named_once_when_tsconfigs_fail_for_several() {
    let mut files = vec![
        PACKAGE,
        HIDDEN_BASE,
        ("config/base.json", "{ "),
        ("src/a.test.js", "import './gone';\n"),
    ];
    for (config, source, test) in [
        ("p/a/tsconfig.json", "{ ", "p/a/a.test.js"),
        ("p/b/tsconfig.json", "{ ", "p/b/b.test.js"),
        ("p/c/tsconfig.json", "{ ", "p/c/c.test.js"),
        ("p/d/tsconfig.json", "{ ", "p/d/d.test.js"),
        // One base at fault for two configs is one cause.
        (
            "a/tsconfig.json",
            r#"{ "extends": "../config/base.json" }"#,
            "a/a.test.js",
        ),
        (
            "b/tsconfig.json",
            r#"{ "extends": "../config/base.json" }"#,
            "b/b.test.js",
        ),
    ] {
        files.extend([(config, source), (test, "import './gone';\n")]);
    }
    let report = check(&project("advice-mixed", &files));
    assert_eq!(
        advice(&report),
        (
            "syntax error in config/base.json at line 1, syntax error in p/a/tsconfig.json at \
             line 1, syntax error in p/b/tsconfig.json at line 1 and 2 more files at fault, and \
             dependencies are not installed (package.json declares them, there is no \
             node_modules)",
            "correct or create the files named, and install dependencies, e.g. `npm ci`, then \
             rerun"
        )
    );
}
