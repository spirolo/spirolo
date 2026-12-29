//! One way to run the built `spirolo` binary, shared by the binary's integration tests.

use assert_cmd::Command;

pub(crate) fn spirolo() -> Command {
    Command::cargo_bin("spirolo").unwrap()
}
