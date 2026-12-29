//! What `spirolo check` says about input it went without that is no source file: a
//! configuration or data file it could not read, a file whose path is not UTF-8 and a
//! directory it could not open. Source files that do not parse are in `check.rs`.

// Test code: `unwrap` and `expect` are how a test fails. clippy.toml allows them in `#[test]`
// functions only, and the helpers of this crate sit outside one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

#[path = "support/command.rs"]
mod command_support;
use command_support::spirolo;

/// A fresh Jest project named after the test that asked for it: a manifest, one source and
/// one test, all of them read.
fn project(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    write(
        &root,
        "package.json",
        r#"{ "name": "repro", "private": true, "devDependencies": { "jest": "^29.0.0" } }"#,
    );
    write(&root, "src/add.js", "export const add = (a, b) => a + b;\n");
    write(
        &root,
        "src/add.test.js",
        "import { add } from './add';\ntest('adds', () => { expect(add(1, 2)).toBe(3); });\n",
    );
    root
}

/// Write `contents` to `path` under `root`, creating parents.
fn write(root: &Path, path: &str, contents: impl AsRef<[u8]>) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, contents).unwrap();
}

/// What `spirolo check <args> <root>` prints.
fn check(root: &Path, args: &[&str]) -> String {
    let output = spirolo()
        .arg("check")
        .args(args)
        .arg(root)
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

/// The lines of a human report between its summary and the first blank line.
fn opening(report: &str) -> Vec<&str> {
    report
        .lines()
        .skip(1)
        .take_while(|line| !line.is_empty())
        .collect()
}

#[test]
fn the_human_view_names_the_data_files_it_could_not_read() {
    // Two configs that are not JSON: neither is a module, and neither was named.
    let root = project("unread-data-human");
    write(&root, "packages/a/package.json", "{ bad\n");
    write(&root, "jest.config.json", "{ \"testMatch\": [ }\n");
    let report = check(&root, &[]);
    assert_eq!(
        opening(&report),
        [
            "Health A (100) on 2 of 4 files",
            "! 2 of 4 files could not be read: nothing in them was checked",
            "  jest.config.json Unexpected token",
            "  packages/a/package.json package.json is not valid JSON: \
             key must be a string at line 1 column 3",
        ],
        "{report}"
    );
}

/// Write a test whose file name holds one byte that is no UTF-8, `src/a<E9>.test.js`: what
/// an archive made under a Latin-1 locale leaves on Linux. macOS and Windows refuse the name.
#[cfg(target_os = "linux")]
fn write_latin1_name(root: &Path) {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::OsStr::from_bytes(b"src/a\xe9.test.js");
    std::fs::write(root.join(name), "test('is', () => {});\n").unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_whose_path_is_not_utf8_is_named_in_an_escaped_form() {
    let root = project("unread-latin1");
    write_latin1_name(&root);
    let report = check(&root, &[]);
    assert_eq!(
        opening(&report),
        [
            "Health A (100) on 2 of 3 files",
            "! 1 of 3 files could not be read: nothing in them was checked",
            "  src/a\\xe9.test.js the path is not valid UTF-8: not read",
        ],
        "{report}"
    );
}

/// `spirolo` run so that `closed`, set to `mode`, cannot be listed by it. Root opens such a
/// directory through a capability, so as root the binary runs without it, through `setpriv`.
/// `None`, with the reason printed, where nothing here can close a directory: the test then
/// skips.
#[cfg(unix)]
fn spirolo_kept_out_of(closed: &Path, mode: u32) -> Option<assert_cmd::Command> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(closed, std::fs::Permissions::from_mode(mode)).unwrap();
    if std::fs::read_dir(closed).is_err() {
        return Some(spirolo());
    }
    let setpriv = |program: &std::ffi::OsStr| {
        let mut command = std::process::Command::new("setpriv");
        command.arg("--bounding-set=-dac_override,-dac_read_search");
        command.arg(program);
        command
    };
    let refused = setpriv("ls".as_ref()).arg(closed).output();
    if refused.is_ok_and(|output| String::from_utf8_lossy(&output.stderr).contains("denied")) {
        let binary = assert_cmd::cargo::cargo_bin("spirolo");
        return Some(assert_cmd::Command::from_std(setpriv(binary.as_ref())));
    }
    eprintln!(
        "skipped: this user lists a directory whatever its mode, and setpriv cannot prevent it"
    );
    None
}

/// What `spirolo <args> <root>` prints when `closed` has mode 000, and its exit code.
/// `None` where no directory can be closed ([`spirolo_kept_out_of`]).
#[cfg(unix)]
fn run_kept_out(root: &Path, closed: &str, args: &[&str]) -> Option<(String, Option<i32>)> {
    run_with_mode(0o000, root, closed, args)
}

/// [`run_kept_out`] with `closed` at `mode`.
#[cfg(unix)]
fn run_with_mode(
    mode: u32,
    root: &Path,
    closed: &str,
    args: &[&str],
) -> Option<(String, Option<i32>)> {
    use std::os::unix::fs::PermissionsExt;
    let closed = root.join(closed);
    let mut command = spirolo_kept_out_of(&closed, mode)?;
    let output = command.args(args).arg(root).output().unwrap();
    // Open again, so that the next run of the test can remove the project.
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o755)).unwrap();
    Some((
        String::from_utf8(output.stdout).unwrap(),
        output.status.code(),
    ))
}

#[cfg(unix)]
#[test]
fn a_directory_spirolo_cannot_open_is_named_once() {
    let root = project("unread-locked");
    write(
        &root,
        "src/locked/deep/more.test.js",
        "test('is', () => {});\n",
    );
    let Some((report, code)) = run_kept_out(&root, "src/locked", &["check"]) else {
        return;
    };
    assert_eq!(
        opening(&report),
        [
            "Health A (100) on 2 files, 1 directory not read",
            "! 1 directory could not be read: nothing in it was checked",
            "  src/locked the directory could not be read: Permission denied (os error 13)",
        ],
        "{report}"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn a_ci_workflow_that_is_not_utf8_is_named() {
    let root = project("unread-workflow");
    write(&root, ".circleci/config.yml", b"jobs: \xe9\n");
    write(&root, ".github/workflows/ci.yml", b"jobs: \xe9\n");
    let report = check(&root, &[]);
    assert_eq!(
        opening(&report)[1..],
        [
            "! 2 of 4 files could not be read: nothing in them was checked",
            "  .circleci/config.yml stream did not contain valid UTF-8",
            "  .github/workflows/ci.yml stream did not contain valid UTF-8",
        ],
        "{report}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_ci_workflow_whose_path_is_not_utf8_is_named_in_an_escaped_form() {
    use std::os::unix::ffi::OsStrExt;
    let root = project("unread-latin1-workflow");
    write(&root, ".github/workflows/ci.yml", "jobs: {}\n");
    let name = std::ffi::OsStr::from_bytes(b".github/workflows/d\xe9.yml");
    std::fs::write(root.join(name), "jobs: {}\n").unwrap();
    let report = check(&root, &[]);
    assert_eq!(
        opening(&report)[1..],
        [
            "! 1 of 3 files could not be read: nothing in them was checked",
            "  .github/workflows/d\\xe9.yml the path is not valid UTF-8: not read",
        ],
        "{report}"
    );
}

#[test]
fn a_data_file_the_model_keeps_a_row_for_is_named_and_counted_once() {
    // A config that is not UTF-8 has a failed `Module` row, unlike one that is not JSON.
    let root = project("unread-data-row");
    write(
        &root,
        "jest.config.json",
        b"{ \"testEnvironment\": \"\xe9\" }\n",
    );
    let report = check(&root, &[]);
    assert_eq!(
        opening(&report),
        [
            "Health A (100) on 2 of 3 files",
            "! 1 of 3 files could not be read: nothing in them was checked",
            "  jest.config.json not valid UTF-8 at byte 22",
        ],
        "{report}"
    );
}

/// The three kinds at once, in the order the views name them. `None` as in [`run_kept_out`].
#[cfg(target_os = "linux")]
fn run_on_all_three(name: &str, args: &[&str]) -> Option<(String, Option<i32>)> {
    let root = project(name);
    write(&root, "jest.config.json", "{ \"testMatch\": [ }\n");
    write_latin1_name(&root);
    write(&root, "src/locked/more.test.js", "test('is', () => {});\n");
    run_kept_out(&root, "src/locked", args)
}

#[cfg(target_os = "linux")]
#[test]
fn the_human_view_counts_files_and_directories_apart() {
    let Some((report, code)) = run_on_all_three("unread-all-human", &["check"]) else {
        return;
    };
    assert_eq!(
        opening(&report),
        [
            "Health A (100) on 2 of 4 files, 1 directory not read",
            "! 2 of 4 files and 1 directory could not be read: nothing in them was checked",
            "  jest.config.json Unexpected token",
            "  src/a\\xe9.test.js the path is not valid UTF-8: not read",
            "  src/locked the directory could not be read: Permission denied (os error 13)",
        ],
        "{report}"
    );
    assert_eq!(code, Some(0));
}

#[cfg(target_os = "linux")]
#[test]
fn the_agent_view_has_one_row_for_each() {
    let Some((rows, code)) = run_on_all_three("unread-all-agent", &["check", "--agent"]) else {
        return;
    };
    assert_eq!(
        rows,
        "diagnostic\terror\tparse_failed\tjest.config.json\tUnexpected token\n\
         diagnostic\terror\tpath_not_utf8\tsrc/a\\xe9.test.js\t\
         the path is not valid UTF-8: not read\n\
         diagnostic\terror\tunreadable_directory\tsrc/locked\t\
         the directory could not be read: Permission denied (os error 13)\n"
    );
    assert_eq!(code, Some(0));
}

#[cfg(target_os = "linux")]
#[test]
fn the_markdown_view_has_one_row_for_each() {
    let args = ["check", "--format", "markdown"];
    let Some((report, code)) = run_on_all_three("unread-all-markdown", &args) else {
        return;
    };
    let (opening, _) = report.split_once("## Rule status").unwrap();
    assert_eq!(
        opening,
        "# Spirolo\n\n\
         2 of 4 files and 1 directory could not be read: nothing in them was checked.\n\n\
         | File | Reason |\n| --- | --- |\n\
         | jest.config.json | Unexpected token |\n\
         | src/a&#92;xe9.test.js | the path is not valid UTF-8: not read |\n\
         | src/locked | the directory could not be read: Permission denied (os error 13) |\n\n"
    );
    assert_eq!(code, Some(0));
}

#[cfg(target_os = "linux")]
#[test]
fn the_json_diagnostics_have_one_entry_for_each_and_no_absolute_path() {
    let args = ["check", "--format", "json"];
    let Some((json, code)) = run_on_all_three("unread-all-json", &args) else {
        return;
    };
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    let named: Vec<(&str, &str)> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["severity"] == "error")
        .map(|diagnostic| {
            (
                diagnostic["code"].as_str().unwrap(),
                diagnostic["file"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        named,
        [
            ("parse_failed", "jest.config.json"),
            ("path_not_utf8", "src/a\\xe9.test.js"),
            ("unreadable_directory", "src/locked"),
        ]
    );
    let diagnostics = json["diagnostics"].to_string();
    assert!(
        !diagnostics.contains(env!("CARGO_TARGET_TMPDIR")),
        "{diagnostics}"
    );
    assert_eq!(code, Some(0));
}

#[cfg(unix)]
#[test]
fn a_project_whose_root_cannot_be_listed_is_not_graded() {
    // Mode 111 lets a process through and lists nothing. A root of mode 000 is an error
    // before the walk: the baseline in it cannot be read.
    let root = project("unread-root");
    let Some((report, code)) = run_with_mode(0o111, &root, "", &["check"]) else {
        return;
    };
    assert_eq!(
        opening(&report),
        [
            "Health not graded: no test found in the files that were read",
            "! 1 directory could not be read: nothing in it was checked",
            "  . the directory could not be read: Permission denied (os error 13)",
        ],
        "{report}"
    );
    assert_eq!(code, Some(0));
}

#[cfg(unix)]
#[test]
fn a_closed_directory_the_walk_never_enters_is_not_named() {
    let root = project("unread-ignored");
    write(&root, ".gitignore", "data/\n");
    write(&root, "data/index.js", "export const a = 1;\n");
    write(&root, "node_modules/a/index.js", "export const a = 1;\n");
    for closed in ["data", "node_modules"] {
        let Some((report, _)) = run_kept_out(&root, closed, &["check"]) else {
            return;
        };
        assert_eq!(opening(&report), ["Health A (100)"], "{closed}: {report}");
    }
}

#[test]
fn a_bad_glob_in_an_ignore_file_above_the_project_is_no_unread_directory() {
    // The walk reports the ignore files above the root it was given, though it applies none.
    let root = project("unread-parent-ignore/project");
    write(&root, "../.gitignore", "{b\n");
    assert_eq!(opening(&check(&root, &[])), ["Health A (100)"]);
}

#[cfg(unix)]
#[test]
fn a_directory_named_like_the_start_of_the_reason_is_still_named() {
    let root = project("unread-the");
    write(&root, "the/more.test.js", "test('is', () => {});\n");
    let Some((report, _)) = run_kept_out(&root, "the", &["check"]) else {
        return;
    };
    assert_eq!(
        opening(&report)[2..],
        ["  the the directory could not be read: Permission denied (os error 13)"],
        "{report}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_named_like_the_escaped_form_of_another_does_not_hide_it() {
    let root = project("unread-latin1-twin");
    write_latin1_name(&root);
    write(&root, "src/a\\xe9.test.js", "test('is', () => {});\n");
    let report = check(&root, &[]);
    assert_eq!(
        opening(&report)[1..],
        [
            "! 1 of 4 files could not be read: nothing in them was checked",
            "  src/a\\xe9.test.js the path is not valid UTF-8: not read",
        ],
        "{report}"
    );
}

#[test]
fn an_ignored_circleci_config_that_is_not_utf8_is_not_named() {
    let root = project("unread-ignored-circleci");
    write(&root, ".gitignore", ".circleci/\n");
    write(&root, ".circleci/config.yml", b"jobs: \xe9\n");
    assert_eq!(opening(&check(&root, &[])), ["Health A (100)"]);
}

#[test]
fn an_ignored_circleci_config_is_still_read_as_a_gate() {
    let root = project("ignored-circleci-gate");
    write(&root, ".gitignore", ".circleci/\n");
    write(
        &root,
        ".circleci/config.yml",
        "jobs:\n  test:\n    steps:\n      - run: npx jest\n",
    );
    let json: serde_json::Value =
        serde_json::from_str(&check(&root, &["--format", "json"])).unwrap();
    let sources: Vec<&str> = json["gates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|gate| gate["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, [".circleci/config.yml"]);
}

/// A fresh workspace whose member `packages/a` has a `package.json` that is not valid JSON,
/// with `files` beside it.
fn broken_member(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    write(
        &root,
        "package.json",
        r#"{ "name": "repro", "private": true, "workspaces": ["packages/*"] }"#,
    );
    write(&root, "packages/a/package.json", "{ bad\n");
    for (path, contents) in files {
        write(&root, path, contents);
    }
    root
}

/// The two lines that name the broken manifest of [`broken_member`] in a run of `files` files.
fn broken_member_warning(files: usize) -> [String; 2] {
    [
        format!("! 1 of {files} files could not be read: nothing in them was checked"),
        "  packages/a/package.json package.json is not valid JSON: \
         key must be a string at line 1 column 3"
            .to_owned(),
    ]
}

#[test]
fn a_test_that_imports_its_runner_is_read_beside_a_broken_manifest() {
    for (name, file, import) in [
        ("vitest", "src/add.test.ts", "vitest"),
        ("vite-plus", "src/add.test.ts", "vite-plus/test"),
        ("jest", "__tests__/add.js", "@jest/globals"),
        ("playwright", "e2e/add.spec.ts", "@playwright/test"),
        (
            "playwright-components",
            "src/add.spec.tsx",
            "@playwright/experimental-ct-react",
        ),
    ] {
        let file = format!("packages/a/{file}");
        let test = format!(
            "import {{ expect, test }} from '{import}';\n\
             test('adds', () => {{ expect(1 + 2).toBe(3); }});\n"
        );
        let root = broken_member(&format!("unread-member-{name}"), &[(&file, &test)]);
        let report = check(&root, &[]);
        assert!(
            report.starts_with("1 files · 1 test files · 1 tests"),
            "{name}: {report}"
        );
        let [count, manifest] = broken_member_warning(2);
        assert_eq!(
            opening(&report),
            ["Health A (100) on 1 of 2 files", &count, &manifest],
            "{name}: {report}"
        );
    }
}

#[test]
fn the_runner_config_beside_a_broken_manifest_still_says_which_files_are_tests() {
    // `add.test.ts` imports Vitest, and Vitest's defaults would collect it: the config does not.
    let root = broken_member(
        "unread-member-config",
        &[
            (
                "packages/a/vitest.config.ts",
                "export default { test: { globals: true, include: ['spec/**/*.ts'] } };\n",
            ),
            (
                "packages/a/spec/add.ts",
                "test('adds', () => { expect(1 + 2).toBe(3); });\n",
            ),
            (
                "packages/a/src/add.test.ts",
                "import { expect, test } from 'vitest';\n\
                 test('adds', () => { expect(1 + 2).toBe(3); });\n",
            ),
        ],
    );
    let output = spirolo()
        .args(["list", "--format", "json"])
        .arg(&root)
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let files: Vec<&str> = json["test_cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| case["file"].as_str().unwrap())
        .collect();
    assert_eq!(files, ["packages/a/spec/add.ts"], "{json}");
}

/// A test on injected globals: which runner it is for is said by the manifest alone.
const GLOBALS_TEST: &str = "test('adds', () => { expect(1 + 2).toBe(3); });\n";

#[test]
fn a_test_only_its_broken_manifest_could_place_is_not_called_missing() {
    let not_graded = "Health not graded: the package.json above a test file could not be read, \
                      so whether that test runs is not known";
    let member = broken_member(
        "unread-runner-member",
        &[("packages/a/src/add.test.js", GLOBALS_TEST)],
    );
    // No workspace here. Jest collects this file and Vitest does not.
    let package = broken_member(
        "unread-runner-package",
        &[("packages/a/__tests__/add.js", GLOBALS_TEST)],
    );
    write(&package, "package.json", r#"{ "name": "repro" }"#);
    for root in [member, package] {
        let report = check(&root, &[]);
        let [count, manifest] = broken_member_warning(2);
        assert_eq!(
            opening(&report),
            [not_graded, &count, &manifest],
            "{report}"
        );
        let markdown = check(&root, &["--format", "markdown"]);
        assert!(markdown.contains(&format!("{not_graded}.\n")), "{markdown}");
    }
}

/// The `orphan-test` rows of a run as `(file, outcome, message)`.
fn orphans(root: &Path) -> Vec<(String, String, String)> {
    let args = ["--all", "--format", "json", "--rule", "orphan-test"];
    let json: serde_json::Value = serde_json::from_str(&check(root, &args)).unwrap();
    let text = |value: &serde_json::Value| value.as_str().unwrap().to_owned();
    json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                text(&row["file"]),
                text(&row["outcome"]),
                text(&row["message"]),
            )
        })
        .collect()
}

/// The [`orphans`] row of a `file` that only the unread `manifest` could place.
fn unplaced(file: &str, manifest: &str) -> (String, String, String) {
    (
        file.to_owned(),
        "could_not_decide".to_owned(),
        format!("whether a runner collects {file} is not known: {manifest} could not be read"),
    )
}

/// The [`orphans`] row of a `file` that no runner collects.
fn never_runs(file: &str) -> (String, String, String) {
    (
        file.to_owned(),
        "finding".to_owned(),
        format!("{file} is a test file no runner collects, so it never runs"),
    )
}

#[test]
fn whether_a_test_only_its_broken_manifest_could_place_runs_is_undecided() {
    let file = "packages/a/__tests__/add.js";
    let nested = broken_member("unread-orphan-nested", &[(file, GLOBALS_TEST)]);
    // The manifest at the root, above a package that declares no runner.
    let root = broken_member("unread-orphan-root", &[(file, GLOBALS_TEST)]);
    write(&root, "package.json", "{ bad\n");
    write(&root, "packages/a/package.json", r#"{ "name": "a" }"#);
    // Both manifests: the nearer one is named.
    let both = broken_member("unread-orphan-both", &[(file, GLOBALS_TEST)]);
    write(&both, "package.json", "{ bad\n");
    // A config beside the manifest leaves the file out: a script may still name another one.
    let config = broken_member("unread-orphan-config", &[(file, GLOBALS_TEST)]);
    write(&config, "package.json", r#"{ "name": "repro" }"#);
    write(
        &config,
        "packages/a/vitest.config.ts",
        "export default { test: { globals: true, include: ['spec/**/*.ts'] } };\n",
    );
    for (project, manifest) in [
        (nested, "packages/a/package.json"),
        (root, "package.json"),
        (both, "packages/a/package.json"),
        (config, "packages/a/package.json"),
    ] {
        assert_eq!(orphans(&project), [unplaced(file, manifest)]);
    }
}

#[test]
fn a_test_the_broken_manifest_leaves_outside_the_workspace_is_undecided() {
    // The package nearer the file declares the runner, but only its parent is a member.
    let file = "packages/a/web/add.test.js";
    let root = broken_member("unread-orphan-lost-member", &[(file, GLOBALS_TEST)]);
    write(
        &root,
        "package.json",
        r#"{ "name": "repro", "private": true, "workspaces": ["packages/a"] }"#,
    );
    write(
        &root,
        "packages/a/web/package.json",
        r#"{ "name": "web", "devDependencies": { "vitest": "^3.0.0" } }"#,
    );
    assert_eq!(orphans(&root), [unplaced(file, "packages/a/package.json")]);
}

#[test]
fn a_test_the_broken_manifest_may_run_with_the_defaults_of_jest_is_undecided() {
    // The config beside the test leaves it out. A Jest run from the root would not read that
    // config, and only the root manifest can say whether there is one.
    let file = "packages/a/__tests__/add.js";
    let root = broken_member("unread-orphan-root-jest", &[(file, GLOBALS_TEST)]);
    write(&root, "package.json", "{ bad\n");
    write(&root, "packages/a/package.json", r#"{ "name": "a" }"#);
    write(
        &root,
        "packages/a/jest.config.js",
        "module.exports = { testMatch: ['**/*.unit.js'] };\n",
    );
    assert_eq!(orphans(&root), [unplaced(file, "package.json")]);

    // A Jest config at the root says what that run collects, and it leaves the file out too.
    write(
        &root,
        "jest.config.js",
        "module.exports = { testMatch: ['**/*.unit.js'] };\n",
    );
    assert_eq!(orphans(&root), [never_runs(file)]);
}

#[test]
fn a_broken_manifest_that_has_no_say_leaves_the_finding() {
    // Between the broken root manifest and the file, a readable one declares Vitest, whose
    // defaults do not collect `__tests__/add.js`. The other broken one is of another package.
    let file = "packages/a/__tests__/add.js";
    let root = broken_member("unread-orphan-decided", &[(file, GLOBALS_TEST)]);
    write(&root, "package.json", "{ bad\n");
    write(&root, "packages/b/package.json", "{ bad\n");
    write(
        &root,
        "packages/a/package.json",
        r#"{ "name": "a", "devDependencies": { "vitest": "^3.0.0" } }"#,
    );
    assert_eq!(orphans(&root), [never_runs(file)]);
}

#[test]
fn a_broken_manifest_makes_no_member_of_a_directory_the_workspace_does_not_name() {
    let test = "import { expect, test } from 'vitest';\n\
                test('adds', () => { expect(1 + 2).toBe(3); });\n";
    let root = broken_member("unread-member-unnamed", &[("archive/a/add.test.ts", test)]);
    write(&root, "archive/a/package.json", "{ bad\n");
    let report = check(&root, &[]);
    assert!(
        report.starts_with("1 files · 0 test files · 0 tests"),
        "{report}"
    );
}
