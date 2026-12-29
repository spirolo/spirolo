//! `spirolo check` on a project whose `tsconfig.json` cannot be loaded, as a checkout before
//! its install: which imports still resolve, which stay unknown, and which rows say so.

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
            (
                "src/Banner.test.tsx",
                "import { readFileSync } from 'fs';\n\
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
    // The manifest declares these, so the install explains them.
    assert_eq!(reason("vitest"), (None, Some("unknown_package")));
    assert_eq!(
        reason("@testing-library/react/pure"),
        (None, Some("unknown_package"))
    );
    assert_eq!(reason("estree"), (None, Some("unknown_package")));
    assert_eq!(reason("fs"), (None, Some("builtin")));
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
