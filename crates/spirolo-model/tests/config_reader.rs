//! What the config reader takes from a Vitest, Jest or Playwright config without running
//! it. Each input is a config written for the test; what a test expects of it is what the
//! runner itself resolves for that file (Jest 30.5.2 `--showConfig`, Vitest 4.1.12 and
//! Playwright 1.65.2 loading it), or what Node 20.20.2 evaluates an expression to.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use spirolo_model::config_reader::{export_parts, merge_into, named_export_parts, read_parts};
use spirolo_model::{Gate, GateFlag, GateTool, PresetImport, Threshold};

/// Read the config `source`, found at `path`, as `tool` reads it.
fn read(tool: GateTool, path: &str, source: &str) -> Gate {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::from_path(path).unwrap()).parse();
    assert!(parsed.diagnostics.is_empty(), "{source} parses");
    let mut gate = Gate::blank(path, tool);
    read_parts(tool, &export_parts(&parsed.program), &mut gate);
    gate
}

/// The truth of each expression once `process.env.CI` is set to a non-empty string, or
/// `None` where it depends on something else. Every decided row prints the same truth from
/// `CI=true node -p 'Boolean(<expression>)'` and from `CI=1`, with `DEBUG` unset and set; each
/// undecided row prints `true` under one of those and `false` under another (`-process.env.CI`
/// is `NaN` for `CI=true` and `-1` for `CI=1`), or under two values of the binding it reads.
const TRUTH_UNDER_CI: &[(&str, Option<bool>)] = &[
    ("true", Some(true)),
    ("false", Some(false)),
    ("process.env.CI", Some(true)),
    ("process.env['CI']", Some(true)),
    ("!process.env.CI", Some(false)),
    ("!!process.env.CI", Some(true)),
    ("Boolean(process.env.CI)", Some(true)),
    ("!Boolean(process.env.CI)", Some(false)),
    ("process.env.CI !== undefined", Some(true)),
    ("process.env.CI === undefined", Some(false)),
    ("undefined !== process.env.CI", Some(true)),
    ("process.env.CI != null", Some(true)),
    ("process.env.CI !== ''", Some(true)),
    ("process.env.CI || process.env.DEBUG", Some(true)),
    ("process.env.DEBUG || process.env.CI", Some(true)),
    ("!process.env.CI || false", Some(false)),
    ("!process.env.CI && process.env.DEBUG", Some(false)),
    ("process.env.CI && true", Some(true)),
    ("process.env.CI ? true : false", Some(true)),
    ("process.env.CI ? false : true", Some(false)),
    ("process.env.DEBUG", None),
    ("options.env.CI", None),
    ("-process.env.CI", None),
    ("Number(process.env.CI)", None),
    ("undefined !== process.env.DEBUG", None),
    ("process.env.CI === expected", None),
    ("process.env.CI && process.env.DEBUG", None),
    ("!process.env.CI || process.env.DEBUG", None),
];

#[test]
fn a_ternary_on_an_expression_around_ci_takes_the_branch_its_truth_under_ci_picks() {
    // Playwright's scaffold writes `retries: process.env.CI ? 2 : 0`; the gate is judged for
    // the build CI runs, so the reader takes the branch the test picks once CI is set, and
    // leaves `retries` unread when the test depends on anything else.
    for &(expression, truth) in TRUTH_UNDER_CI {
        let gate = read(
            GateTool::Playwright,
            "playwright.config.ts",
            &format!("export default {{ retries: ({expression}) ? 1 : 0 }};"),
        );
        let unread = gate
            .unread
            .contains(&"`retries` is not a number literal".to_owned());
        assert_eq!(
            (gate.retries, unread),
            match truth {
                Some(true) => (Some(1), false),
                Some(false) => (Some(0), false),
                None => (None, true),
            },
            "{expression}"
        );
    }
}

#[test]
fn forbid_only_reads_as_a_literal_or_as_set_under_ci() {
    // Playwright resolves both to `forbidOnly: true` in a CI build (`config.forbidOnly` of
    // `CI=true npx playwright test --list --reporter=json`).
    let forbid_only = |value: &str| {
        read(
            GateTool::Playwright,
            "playwright.config.ts",
            &format!("export default {{ forbidOnly: {value} }};"),
        )
        .forbid_only
    };
    assert_eq!(forbid_only("true"), Some(GateFlag::True));
    assert_eq!(
        forbid_only("!!process.env.CI"),
        Some(GateFlag::CiConditional)
    );
}

#[test]
fn retries_read_as_a_whole_count_and_any_other_number_is_unread() {
    // Playwright keeps `retries` as written: `2`, `1.5` and `5e9` all come back unchanged in
    // `npx playwright test --list --reporter=json`. Only a whole count a `u32` holds is one
    // the reader can carry without rounding it.
    let retries = |value: &str| {
        let gate = read(
            GateTool::Playwright,
            "playwright.config.ts",
            &format!("export default {{ retries: {value} }};"),
        );
        let unread = gate.unread == ["`retries` is not a number literal"];
        (gate.retries, unread)
    };
    assert_eq!(retries("2"), (Some(2), false));
    assert_eq!(retries("1.5"), (None, true));
    assert_eq!(retries("5e9"), (None, true));
}

#[test]
fn vitest_mock_resets_read_as_literals_and_a_binding_is_recorded_unread() {
    // Vitest resolves `restoreMocks: false` and `mockReset: true` as written; `isCI` is only
    // known once the file runs, so the reader records it rather than guessing.
    let gate = read(
        GateTool::Vitest,
        "vitest.config.ts",
        "const isCI = !!process.env.CI;\n\
         export default { test: { restoreMocks: false, mockReset: true, clearMocks: isCI } };",
    );
    assert_eq!(
        (gate.restore_mocks, gate.reset_mocks, gate.clear_mocks),
        (Some(false), Some(true), None)
    );
    assert_eq!(gate.unread, ["`clearMocks` is not a boolean literal"]);
}

#[test]
fn jest_root_dir_reads_a_path_from_the_configs_directory_or_the_root_and_records_any_other_call() {
    // `jest --showConfig` of this file in `packages/web` gives `rootDir` as that directory
    // for `__dirname`, the directory Jest runs from for `process.cwd()`, and `packages` for
    // `'..'`, for `root` and for `findRoot()`; the reader would have to run the file to know
    // the last two.
    let root_dir = |value: &str| {
        let gate = read(
            GateTool::Jest,
            "packages/web/jest.config.js",
            &format!(
                "const root = require('path').join(__dirname, '..');\n\
                 function findRoot() {{ return root; }}\n\
                 module.exports = {{ rootDir: {value} }};"
            ),
        );
        let unread = gate.unread == ["`rootDir` is not a static project-relative path"];
        (gate.collection_root, unread)
    };
    assert_eq!(
        root_dir("__dirname"),
        (Some("packages/web".to_owned()), false)
    );
    assert_eq!(root_dir("process.cwd()"), (Some(String::new()), false));
    assert_eq!(root_dir("'..'"), (Some("packages".to_owned()), false));
    assert_eq!(root_dir("findRoot()"), (None, true));
    assert_eq!(root_dir("root"), (None, true));
}

#[test]
fn a_playwright_test_dir_joined_to_the_configs_directory_reads_as_the_path_it_names() {
    // Playwright resolves each spelling to the `e2e` folder beside the config (`testDir` of
    // every project in `npx playwright test --list --reporter=json`).
    let test_dir = |value: &str| {
        read(
            GateTool::Playwright,
            "playwright.config.ts",
            &format!(
                "import path, {{ join }} from 'node:path';\n\
                 export default {{ testDir: {value} }};"
            ),
        )
        .test_dir
    };
    for spelling in [
        "path.join(__dirname, 'e2e')",
        "join(__dirname, 'e2e')",
        "path.resolve(__dirname, '.', './e2e/')",
    ] {
        assert_eq!(test_dir(spelling).as_deref(), Some("e2e"), "{spelling}");
    }
}

#[test]
fn playwright_projects_read_as_their_names_in_order() {
    // The JSON reporter lists the projects `chromium` then `firefox`.
    let gate = read(
        GateTool::Playwright,
        "playwright.config.ts",
        "export default { projects: [{ name: 'chromium' }, { name: 'firefox' }] };",
    );
    assert_eq!(gate.projects, ["chromium", "firefox"]);
}

#[test]
fn a_vitest_setup_file_resolved_from_the_configs_directory_reads_as_a_relative_path() {
    // Vitest resolves the entry to the `setup.ts` beside the config.
    let gate = read(
        GateTool::Vitest,
        "vitest.config.ts",
        "import path from 'node:path';\n\
         export default { test: { setupFiles: [path.resolve(__dirname, 'setup.ts')] } };",
    );
    assert_eq!(gate.setup_files, ["./setup.ts"]);
}

#[test]
fn an_include_template_without_substitutions_reads_as_its_text_and_one_with_is_unread() {
    // Vitest resolves `include` to `test/**/*.test.ts` and `src/**/*.test.ts`; the second
    // comes from `dir`, which the reader would have to run the file to know.
    let gate = read(
        GateTool::Vitest,
        "vitest.config.ts",
        "const dir = 'src';\n\
         export default { test: { include: [`test/**/*.test.ts`, `${dir}/**/*.test.ts`] } };",
    );
    assert_eq!(gate.include, ["test/**/*.test.ts"]);
    assert_eq!(
        gate.unread,
        ["an entry of `include` that is not a string literal"]
    );
}

#[test]
fn a_jest_module_name_mapper_reads_each_pattern_with_its_paths_as_written() {
    // `jest --showConfig` gives the same patterns and paths in the same order, with
    // `<rootDir>` replaced by the directory, which the reader keeps as written.
    let gate = read(
        GateTool::Jest,
        "jest.config.js",
        r"module.exports = {
            moduleNameMapper: {
              '^@/(.*)$': '<rootDir>/src/$1',
              '\\.css$': ['identity-obj-proxy', '<rootDir>/style-stub.js'],
            },
          };",
    );
    assert_eq!(
        gate.module_name_mapper,
        [
            ("^@/(.*)$".to_owned(), vec!["<rootDir>/src/$1".to_owned()]),
            (
                r"\.css$".to_owned(),
                vec![
                    "identity-obj-proxy".to_owned(),
                    "<rootDir>/style-stub.js".to_owned()
                ]
            ),
        ]
    );
}

#[test]
fn a_vitest_merge_takes_a_later_threshold_for_its_metric_keeps_the_others_and_any_resolver() {
    // Vitest resolves the thresholds to `lines: 90, statements: 70` and keeps the later
    // part's `resolveSnapshotPath`. The reader lists them by metric, wherever the later part
    // puts its own.
    let gate = read(
        GateTool::Vitest,
        "vitest.config.ts",
        "import { defineConfig, mergeConfig } from 'vitest/config';
         export default mergeConfig(
           { test: { coverage: { thresholds: { lines: 80, statements: 70 } } } },
           defineConfig({
             test: {
               coverage: { thresholds: { lines: 90 } },
               resolveSnapshotPath: (path, extension) => path + extension,
             },
           }),
         );",
    );
    assert_eq!(
        gate.thresholds,
        [
            Threshold {
                metric: "lines".to_owned(),
                value: 90.0
            },
            Threshold {
                metric: "statements".to_owned(),
                value: 70.0
            },
        ]
    );
    assert!(gate.snapshot_resolver);
}

#[test]
fn a_required_jest_bases_module_name_mapper_stays_under_a_config_that_sets_none() {
    // The preset follower reads the module a config requires and merges the config's own
    // fields over it. `jest --showConfig` of `module.exports = require('./jest.base.js')`
    // gives the base's mapper. (Jest's own `preset:` key is followed another way, which
    // takes only the preset's setup files and mock flags.)
    let mut gate = read(
        GateTool::Jest,
        "jest.base.js",
        "module.exports = { moduleNameMapper: { '^@/(.*)$': '<rootDir>/src/$1' } };",
    );
    let config = read(
        GateTool::Jest,
        "jest.config.js",
        "module.exports = require('./jest.base.js');",
    );
    assert_eq!(
        config.preset_imports,
        [PresetImport {
            specifier: "./jest.base.js".to_owned(),
            name: None,
        }]
    );
    merge_into(&mut gate, config);
    assert_eq!(
        gate.module_name_mapper,
        [("^@/(.*)$".to_owned(), vec!["<rootDir>/src/$1".to_owned()])]
    );
}

#[test]
fn an_assignment_to_another_name_or_member_is_not_a_commonjs_export() {
    // `jest --showConfig` gives `testMatch` as the config's own: the assignments before
    // `module.exports` set other things.
    let gate = read(
        GateTool::Jest,
        "jest.config.js",
        "process.env.TZ = 'UTC';
         let isCI;
         isCI = !!process.env.CI;
         module.id = 'jest-config';
         module.exports = { testMatch: ['**/*.spec.js'] };",
    );
    assert_eq!(gate.include, ["**/*.spec.js"]);
}

#[test]
fn a_default_export_naming_an_exported_const_reads_that_consts_object() {
    // Vitest resolves `include` and `setupFiles` from `config`; `path` is the only import,
    // and it binds another name.
    let gate = read(
        GateTool::Vitest,
        "vitest.config.ts",
        "import path from 'node:path';
         export const config = {
           test: { include: ['src/**/*.test.ts'], setupFiles: [path.resolve(__dirname, 'setup.ts')] },
         };
         export default config;",
    );
    assert!(gate.preset_imports.is_empty());
    assert_eq!(
        (gate.include, gate.setup_files),
        (
            vec!["src/**/*.test.ts".to_owned()],
            vec!["./setup.ts".to_owned()]
        )
    );
}

#[test]
fn a_presets_named_export_reads_its_local_object_or_the_module_it_re_exports() {
    // A config that imports `base` from this preset resolves `include` to
    // `src/**/*.test.ts` under Vitest; one that imports `browser` gets the `strict` export
    // of `./strict.mjs`, and one that imports `node` the default export of `./node.mjs`
    // (Node imports that module's default through it), which the preset follower reads next.
    let source = "import { defineConfig } from 'vitest/config';
         const base = defineConfig({ test: { include: ['src/**/*.test.ts'] } });
         export { base };
         export { strict as browser } from './strict.mjs';
         export { default as node } from './node.mjs';";
    let allocator = Allocator::default();
    let program = Parser::new(&allocator, source, SourceType::mjs())
        .parse()
        .program;
    let named = |name| {
        let mut gate = Gate::blank("preset.mjs", GateTool::Vitest);
        read_parts(
            GateTool::Vitest,
            &named_export_parts(&program, name),
            &mut gate,
        );
        gate
    };
    assert_eq!(named("base").include, ["src/**/*.test.ts"]);
    assert_eq!(
        named("browser").preset_imports,
        [PresetImport {
            specifier: "./strict.mjs".to_owned(),
            name: Some("strict".to_owned()),
        }]
    );
    assert_eq!(
        named("node").preset_imports,
        [PresetImport {
            specifier: "./node.mjs".to_owned(),
            name: None,
        }]
    );
}

#[test]
fn a_config_the_reader_cannot_see_into_is_recorded_with_its_reason() {
    // Each of these resolves under its runner (`jest --showConfig`, Vitest) only by running
    // the file: a function, a local factory given a name, a wrapper given a function, a
    // spread module.
    let cases = [
        (
            GateTool::Jest,
            "jest.config.js",
            "module.exports = async () => ({ testMatch: ['**/*.spec.js'] });",
            "the export is a function the reader does not evaluate",
        ),
        (
            GateTool::Jest,
            "jest.config.js",
            "function createConfig(name) { return { displayName: name, testMatch: ['**/*.spec.js'] }; }
             module.exports = createConfig('web');",
            "`createConfig(…)` is passed a value that is not an object literal",
        ),
        (
            GateTool::Vitest,
            "vitest.config.ts",
            "import * as vitest from 'vitest/config';
             export default vitest.defineConfig(() => ({ test: { include: ['src/**/*.test.ts'] } }));",
            "`defineConfig(…)` is passed a function the reader does not evaluate",
        ),
        (
            GateTool::Vitest,
            "vitest.config.ts",
            "import base from './base.mjs';
             export default { ...base, test: { include: ['src/**/*.test.ts'] } };",
            "a spread (`...`) in the config object",
        ),
    ];
    for (tool, path, source, reason) in cases {
        let gate = read(tool, path, source);
        assert_eq!(
            (gate.unread, gate.preset_imports),
            (vec![reason.to_owned()], Vec::new()),
            "{source}"
        );
        assert!(gate.opaque, "{source}");
    }
}
