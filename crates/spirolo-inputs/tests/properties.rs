//! Every public reader of this crate returns for any bytes, without panicking, and reads the
//! same bytes the same way twice. The release build aborts on a panic, so a report that makes
//! a reader panic would end the whole run.
//!
//! Each input is either random bytes or text written in the reader's format with every value
//! drawn at random, so that the cases reach past the first parse error.

use std::fmt;

use proptest::prelude::*;
use spirolo_inputs::read_numstat;

/// The bytes a reader is given, shown as an escaped byte string when a case fails.
#[derive(Clone)]
struct Bytes(Vec<u8>);

impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "b\"{}\"", self.0.escape_ascii())
    }
}

/// Up to 4 KiB of random bytes, invalid UTF-8 included.
fn random_bytes() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..4096)
}

/// Random bytes, or the bytes `format` writes.
fn bytes(format: impl Strategy<Value = Vec<u8>>) -> impl Strategy<Value = Bytes> {
    prop_oneof![random_bytes(), format].prop_map(Bytes)
}

/// Up to `len` parts, each a piece of the format or one to three random bytes, end to end.
fn spliced(pieces: &'static [&'static str], len: usize) -> impl Strategy<Value = Vec<u8>> {
    let part = prop_oneof![
        4 => prop::sample::select(pieces).prop_map(|piece| piece.as_bytes().to_vec()),
        1 => prop::collection::vec(any::<u8>(), 1..4),
    ];
    prop::collection::vec(part, 0..len).prop_map(|parts| parts.concat())
}

/// Lines of `git log --numstat`: numstat lines, whose paths mix the rename and quoting syntax,
/// and the commit headers and messages around them.
fn numstat() -> impl Strategy<Value = Vec<u8>> {
    const COUNTS: &[&str] = &["0", "1", "42", "-", "18446744073709551616", " ", "x"];
    const PATH: &[&str] = &[
        "src/", "a", "b.ts", "{", "}", " => ", "\"", "\\", "\\t", "\\303", "\\251", "\\7", "é",
        "//", "\t",
    ];
    const OTHER: &[&str] = &[
        "commit ",
        "0123abc",
        "Author: ",
        "AuthorDate: ",
        "Commit: ",
        "CommitDate: ",
        "Date: ",
        "Merge: ",
        "    ",
        "message",
        "\r",
    ];
    let line = prop_oneof![
        3 => (spliced(COUNTS, 2), spliced(COUNTS, 2), spliced(PATH, 10))
            .prop_map(|fields| <[Vec<u8>; 3]>::from(fields).join(&b'\t')),
        1 => spliced(OTHER, 4),
    ];
    prop::collection::vec(line, 0..48).prop_map(|lines| lines.join(&b'\n'))
}

proptest! {
    #[test]
    fn read_numstat_returns_on_any_bytes(Bytes(bytes) in bytes(numstat())) {
        prop_assert_eq!(read_numstat("churn.txt", &bytes), read_numstat("churn.txt", &bytes));
    }
}
