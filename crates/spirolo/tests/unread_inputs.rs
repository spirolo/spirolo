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
