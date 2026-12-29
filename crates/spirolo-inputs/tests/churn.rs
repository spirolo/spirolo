//! The churn reader on input it did not write: `git log --numstat` output in, one churn row
//! per path and diagnostics out. A numstat line is read or reported, and never ends the run.
//!
//! Every log here is written by hand in the shape git documents for `--numstat`
//! (`added<TAB>deleted<TAB>path`, `-` for a binary file, `{old => new}` for a rename), on
//! invented paths. The quoted paths are written as git 2.43.0 writes them with its default
//! `core.quotePath`, checked against `git log --numstat --format=` in a scratch repository
//! holding files and renames with those names.

#[allow(dead_code)]
mod damage;

use proptest::prelude::*;
use spirolo_inputs::{read_numstat, ChurnTable};
use spirolo_model::{Churn, Diagnostic, Severity};

/// One expected churn row.
fn churn(path: &str, added: u64, deleted: u64) -> Churn {
    Churn {
        path: path.to_owned(),
        added,
        deleted,
    }
}

/// The diagnostic the reader gives for line `line` of `churn.txt` when it holds `text`.
fn unreadable(line: usize, text: &str) -> Diagnostic {
    Diagnostic {
        code: "churn_line_unreadable".to_owned(),
        severity: Severity::Warning,
        file: Some("churn.txt".to_owned()),
        span: None,
        message: format!("line {line} is not `added<TAB>deleted<TAB>path`: `{text}`"),
    }
}

/// `git log --numstat` without `--format=`: each commit's header and indented message sit
/// above its numstat lines, and a merge commit has a `Merge:` line and no numstat lines.
const WITH_HEADERS: &str = "\
commit 3f2a9c1d5e7b8a6f4c2d1e0f9a8b7c6d5e4f3a2b
Author: Ada Example <ada@example.com>
Date:   Mon Mar 2 10:15:00 2026 +0100

    Round prices to cents

    Totals drifted by a cent on long baskets.

4\t2\tsrc/price.ts
10\t0\tsrc/price.test.ts

commit 9b8a7c6d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b
Merge: 1a2b3c4 5d6e7f8
Author: Ada Example <ada@example.com>
Date:   Sun Mar 1 18:02:11 2026 +0100

    Merge branch 'basket'

commit 1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b
Author: Ada Example <ada@example.com>
Date:   Sun Mar 1 17:40:09 2026 +0100

    Add the basket

25\t0\tsrc/basket.ts
";

#[test]
fn numstat_lines_under_commit_headers_become_one_row_per_path_sorted_by_path() {
    let table = read_numstat("churn.txt", WITH_HEADERS.as_bytes());

    assert_eq!(table.diagnostics, vec![]);
    assert_eq!(
        table.churn,
        vec![
            churn("src/basket.ts", 25, 0),
            churn("src/price.test.ts", 10, 0),
            churn("src/price.ts", 4, 2),
        ]
    );
}

/// `git log --numstat --format=` on a scratch repository of four commits, the newest a merge:
/// the numstat lines alone. The logs below are the same history in other formats, as git
/// 2.43.0 writes them.
const NUMSTAT_ONLY: &str = "\
1\t0\tsrc/basket.ts
3\t0\tsrc/price.ts
2\t0\tsrc/basket.ts
";

/// `git log --numstat --format=full`: each header adds a `Commit:` line.
const FORMAT_FULL: &str = "\
commit 9fd9be7b921a69f7a852ed553edf1af07a1159e6
Merge: f66bc22 8228b34
Author: Ada Example <ada@example.com>
Commit: Ben Example <ben@example.com>

    Merge branch 'price'

commit f66bc22189c7451f1c29b377b555bec41e6f5483
Author: Ada Example <ada@example.com>
Commit: Ben Example <ben@example.com>

    Count the basket

1\t0\tsrc/basket.ts

commit 8228b34d5b264d3873bc5ad5d948a77d704f1336
Author: Ada Example <ada@example.com>
Commit: Ben Example <ben@example.com>

    Round prices to cents

3\t0\tsrc/price.ts

commit 2aa5f55f8f3242d977713b3fc98956cf5989da63
Author: Ada Example <ada@example.com>
Commit: Ben Example <ben@example.com>

    Add the basket

2\t0\tsrc/basket.ts
";

#[test]
fn a_log_in_format_full_yields_the_rows_of_its_numstat_lines_and_no_diagnostic() {
    let table = read_numstat("churn.txt", FORMAT_FULL.as_bytes());

    assert_eq!(table, read_numstat("churn.txt", NUMSTAT_ONLY.as_bytes()));
    assert_eq!(
        table.churn,
        vec![churn("src/basket.ts", 3, 0), churn("src/price.ts", 3, 0)]
    );
    assert_eq!(table.diagnostics, vec![]);
}

/// `git log --numstat --format=fuller`: each header also dates the author and the commit.
const FORMAT_FULLER: &str = "\
commit 9fd9be7b921a69f7a852ed553edf1af07a1159e6
Merge: f66bc22 8228b34
Author:     Ada Example <ada@example.com>
AuthorDate: Sun Mar 1 17:40:09 2026 +0100
Commit:     Ben Example <ben@example.com>
CommitDate: Mon Mar 2 10:15:00 2026 +0100

    Merge branch 'price'

commit f66bc22189c7451f1c29b377b555bec41e6f5483
Author:     Ada Example <ada@example.com>
AuthorDate: Sun Mar 1 17:40:09 2026 +0100
Commit:     Ben Example <ben@example.com>
CommitDate: Sun Mar 1 17:41:00 2026 +0100

    Count the basket

1\t0\tsrc/basket.ts

commit 8228b34d5b264d3873bc5ad5d948a77d704f1336
Author:     Ada Example <ada@example.com>
AuthorDate: Sun Mar 1 17:40:09 2026 +0100
Commit:     Ben Example <ben@example.com>
CommitDate: Sun Mar 1 17:41:00 2026 +0100

    Round prices to cents

3\t0\tsrc/price.ts

commit 2aa5f55f8f3242d977713b3fc98956cf5989da63
Author:     Ada Example <ada@example.com>
AuthorDate: Sun Mar 1 17:40:09 2026 +0100
Commit:     Ben Example <ben@example.com>
CommitDate: Sun Mar 1 17:41:00 2026 +0100

    Add the basket

2\t0\tsrc/basket.ts
";

#[test]
fn a_log_in_format_fuller_yields_the_rows_of_its_numstat_lines_and_no_diagnostic() {
    let table = read_numstat("churn.txt", FORMAT_FULLER.as_bytes());

    assert_eq!(table, read_numstat("churn.txt", NUMSTAT_ONLY.as_bytes()));
    assert_eq!(
        table.churn,
        vec![churn("src/basket.ts", 3, 0), churn("src/price.ts", 3, 0)]
    );
    assert_eq!(table.diagnostics, vec![]);
}

#[test]
fn a_numstat_line_whose_path_holds_a_header_word_still_counts() {
    let table = read_numstat("churn.txt", b"2\t0\tdocs/commit notes.md\n");

    assert_eq!(table.churn, vec![churn("docs/commit notes.md", 2, 0)]);
    assert_eq!(table.diagnostics, vec![]);
}

#[test]
fn a_log_with_no_lines_or_only_blank_ones_yields_no_rows_and_no_diagnostics() {
    assert_eq!(read_numstat("churn.txt", b""), ChurnTable::default());
    assert_eq!(
        read_numstat("churn.txt", b"\n  \n\n"),
        ChurnTable::default()
    );
}

#[test]
fn a_path_changed_by_several_commits_sums_its_added_and_its_deleted_lines_apart() {
    let table = read_numstat(
        "churn.txt",
        b"5\t1\tsrc/price.ts\n7\t0\tsrc/basket.ts\n\n30\t20\tsrc/price.ts\n0\t4\tsrc/price.ts\n",
    );

    assert_eq!(table.diagnostics, vec![]);
    assert_eq!(
        table.churn,
        vec![
            churn("src/basket.ts", 7, 0),
            churn("src/price.ts", 5 + 30, 1 + 20 + 4),
        ]
    );
}

/// Git never writes a count near `u64::MAX`, but the user supplies the file: a sum that would
/// pass it stays at it, the most lines a row can hold.
#[test]
fn a_path_whose_counts_sum_past_the_largest_count_holds_the_largest_count() {
    let table = read_numstat(
        "churn.txt",
        b"18446744073709551615\t1\tsrc/price.ts\n\
          1\t18446744073709551615\tsrc/price.ts\n",
    );

    assert_eq!(table.diagnostics, vec![]);
    assert_eq!(table.churn, vec![churn("src/price.ts", u64::MAX, u64::MAX)]);
}

#[test]
fn a_rename_counts_toward_its_new_path_and_a_binary_row_adds_no_lines() {
    let table = read_numstat(
        "churn.txt",
        b"3\t1\tsrc/{cart => basket}/total.ts\n\
          2\t2\t{lib => src}/tax.ts\n\
          0\t0\tsrc/{money.js => money.ts}\n\
          5\t0\tsrc/{ => money}/round.ts\n\
          1\t1\tsrc/{legacy => }/vat.ts\n\
          0\t0\tdocs/pricing.md => notes/prices.md\n\
          -\t-\tassets/logo.png\n",
    );

    // The new side of each rename, and no doubled slash where a side is empty.
    assert_eq!(table.diagnostics, vec![]);
    assert_eq!(
        table.churn,
        vec![
            churn("assets/logo.png", 0, 0),
            churn("notes/prices.md", 0, 0),
            churn("src/basket/total.ts", 3, 1),
            churn("src/money.ts", 0, 0),
            churn("src/money/round.ts", 5, 0),
            churn("src/tax.ts", 2, 2),
            churn("src/vat.ts", 1, 1),
        ]
    );
}

#[test]
fn a_line_cut_short_is_a_diagnostic_and_the_lines_around_it_still_count() {
    let table = read_numstat(
        "churn.txt",
        b"0\t13\tsrc/basket.ts\n\n5\t5\n2\t0\tsrc/price.ts\n",
    );

    assert_eq!(
        table.churn,
        vec![churn("src/basket.ts", 0, 13), churn("src/price.ts", 2, 0)]
    );
    assert_eq!(table.diagnostics, vec![unreadable(3, "5\t5")]);
}

/// A log has no end marker, so a log cut short reads as a shorter log and nothing says it was
/// cut: a limit of the format (#134). A cut inside a line leaves a last line read as it stands:
/// a numstat line toward `src/pr`, or a line that is neither a header nor a numstat line.
#[test]
fn a_log_cut_short_reads_as_a_shorter_log_and_its_last_line_as_it_stands() {
    let cut = |end: usize| read_numstat("churn.txt", &WITH_HEADERS.as_bytes()[..end]);
    let first = WITH_HEADERS.find("4\t2\tsrc/price.ts").unwrap();
    let second = WITH_HEADERS.find("10\t0\tsrc/price.test.ts").unwrap();

    assert_eq!(cut("commit ".len()), ChurnTable::default());
    assert_eq!(
        cut(second),
        ChurnTable {
            churn: vec![churn("src/price.ts", 4, 2)],
            diagnostics: vec![],
        }
    );
    assert_eq!(
        cut(first + "4\t2\tsrc/pr".len()),
        ChurnTable {
            churn: vec![churn("src/pr", 4, 2)],
            diagnostics: vec![],
        }
    );
    assert_eq!(
        cut("comm".len()),
        ChurnTable {
            churn: vec![],
            diagnostics: vec![unreadable(1, "comm")],
        }
    );
    assert_eq!(
        cut(first + "4\t2".len()),
        ChurnTable {
            churn: vec![],
            diagnostics: vec![unreadable(9, "4\t2")],
        }
    );
}

/// Git writes a tab in a path quoted, as `\t`, so a tab past the second one belongs to no
/// path: here a damaged newline ran two numstat lines together. The line is a diagnostic,
/// not one path that swallowed the second line's counts and path.
#[test]
fn two_lines_run_together_are_a_diagnostic_not_a_path_holding_a_tab() {
    let table = read_numstat(
        "churn.txt",
        b"0\t13\tsrc/basket.ts\n4\t2\tsrc/price.ts\x0010\t0\tsrc/price.test.ts\n",
    );

    assert_eq!(table.churn, vec![churn("src/basket.ts", 0, 13)]);
    assert_eq!(
        table.diagnostics,
        vec![unreadable(
            2,
            "4\t2\tsrc/price.ts\x0010\t0\tsrc/price.test.ts"
        )]
    );
}

/// `git log --stat`: the wrong format, a diffstat where a numstat was asked for.
const DIFFSTAT: &str = "\
commit 3f2a9c1d5e7b8a6f4c2d1e0f9a8b7c6d5e4f3a2b
Author: Ada Example <ada@example.com>
Date:   Mon Mar 2 10:15:00 2026 +0100

    Round prices to cents

 src/price.ts | 6 ++++--
 1 file changed, 4 insertions(+), 2 deletions(-)
";

#[test]
fn a_diffstat_is_not_a_numstat_and_each_of_its_lines_is_a_diagnostic() {
    let table = read_numstat("churn.txt", DIFFSTAT.as_bytes());

    // The commit header and message are tolerated; the file line and the summary are not.
    assert_eq!(table.churn, vec![]);
    assert_eq!(
        table.diagnostics,
        vec![
            unreadable(7, " src/price.ts | 6 ++++--"),
            unreadable(8, " 1 file changed, 4 insertions(+), 2 deletions(-)"),
        ]
    );
}

/// A closing brace before the opening one is not git's `prefix{old => new}suffix` rename form.
#[test]
fn a_path_with_its_closing_brace_before_its_opening_brace_is_a_plain_path() {
    let table = read_numstat("churn.txt", b"3\t1\tsrc/a}b{c.ts\n");

    assert_eq!(
        table.churn,
        vec![Churn {
            path: "src/a}b{c.ts".to_owned(),
            added: 3,
            deleted: 1,
        }]
    );
    assert_eq!(table.diagnostics, vec![]);
}

/// With its default `core.quotePath`, git quotes a path that holds a byte above 0x7F and writes
/// each such byte as a three-digit octal escape: `héllo.ts` is `"h\303\251llo.ts"`.
#[test]
fn a_quoted_path_reads_its_octal_escapes_as_utf8() {
    let table = read_numstat("churn.txt", b"1\t2\t\"h\\303\\251llo.ts\"\n");

    assert_eq!(table.churn, vec![churn("héllo.ts", 1, 2)]);
    assert_eq!(table.diagnostics, vec![]);
}

/// Git writes a tab, a newline and the other C control characters it names as `\t`, `\n`, ...,
/// and a quote and a backslash as `\"` and `\\`; other control bytes are octal (`\177`).
#[test]
fn a_quoted_path_reads_its_named_escapes_as_the_characters_they_name() {
    let table = read_numstat(
        "churn.txt",
        b"0\t0\t\"c\\a\\b\\t\\n\\v\\f\\r\\\"\\\\.ts\"\n\
          1\t0\t\"tab\\tq\\\"b\\\\\\\\s.ts\"\n\
          0\t0\t\"del\\177.ts\"\n",
    );

    assert_eq!(table.diagnostics, vec![]);
    assert_eq!(
        table.churn,
        vec![
            churn("c\u{7}\u{8}\t\n\u{b}\u{c}\r\"\\.ts", 0, 0),
            churn("del\u{7f}.ts", 0, 0),
            churn("tab\tq\"b\\\\s.ts", 1, 0),
        ]
    );
}

/// When either side of a rename needs quotes, git writes no `{old => new}` group: it writes
/// both paths whole, `old => new`, and quotes each side that needs it on its own, whether the
/// paths share a prefix or a suffix or not.
#[test]
fn a_rename_whose_paths_git_quotes_counts_toward_its_new_path() {
    let table = read_numstat(
        "churn.txt",
        b"3\t1\t\"src/dir/h\\303\\251llo.ts\" => \"src/dir/w\\303\\266rld.ts\"\n\
          2\t2\t\"pl\\303\\251.ts\" => \"\\303\\244/pl\\303\\251.ts\"\n\
          1\t0\tplain.ts => \"pl\\303\\251.ts\"\n\
          0\t4\t\"\\303\\244/plain.ts\" => b/plain.ts\n",
    );

    assert_eq!(table.diagnostics, vec![]);
    assert_eq!(
        table.churn,
        vec![
            churn("b/plain.ts", 0, 4),
            churn("plé.ts", 1, 0),
            churn("src/dir/wörld.ts", 3, 1),
            churn("ä/plé.ts", 2, 2),
        ]
    );
}

/// Renaming a file whose name is not UTF-8 (`menü.ts` in Latin-1) to its UTF-8 spelling: the
/// old side does not read as UTF-8, but the line counts toward the new path, which does.
#[test]
fn a_rename_from_a_path_that_is_not_utf8_counts_toward_its_new_path() {
    let table = read_numstat(
        "churn.txt",
        b"1\t0\t\"men\\374.ts\" => \"men\\303\\274.ts\"\n",
    );

    assert_eq!(table.diagnostics, vec![]);
    assert_eq!(table.churn, vec![churn("menü.ts", 1, 0)]);
}

/// The diagnostic the reader gives for line `line` of `churn.txt` when its path is quoted and
/// does not decode.
fn undecodable(line: usize, text: &str) -> Diagnostic {
    Diagnostic {
        message: format!("line {line} has a quoted path that does not decode: `{text}`"),
        ..unreadable(line, text)
    }
}

/// `\9` is an escape git never writes, and `\374` alone (`ü` in Latin-1, as git writes a file
/// name that is not UTF-8) is not UTF-8.
#[test]
fn a_quoted_path_that_does_not_decode_is_a_diagnostic_and_the_lines_around_it_still_count() {
    let table = read_numstat(
        "churn.txt",
        b"4\t2\tsrc/price.ts\n\
          1\t1\t\"bad\\9.ts\"\n\
          3\t0\t\"men\\374.ts\"\n\
          2\t2\t\"src/h\\303\\251llo.ts\"\n",
    );

    assert_eq!(
        table.churn,
        vec![churn("src/héllo.ts", 2, 2), churn("src/price.ts", 4, 2)]
    );
    assert_eq!(
        table.diagnostics,
        vec![
            undecodable(2, "1\t1\t\"bad\\9.ts\""),
            undecodable(3, "3\t0\t\"men\\374.ts\""),
        ]
    );
}

// ------------------------------------------------------------ damaged copies

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// A copy of a valid log with one byte replaced reads without panicking, and yields fewer
    /// rows only with a diagnostic the intact log does not give. A log has no whole-report
    /// failure: each line is read or reported on its own. Cuts are left out by choice (#134):
    /// a log has no end marker, so nothing says a log was cut short, a limit of the format
    /// that `read_numstat` documents and a test above pins.
    #[test]
    fn a_damaged_log_loses_rows_only_with_a_diagnostic_that_says_so(
        copy in damage::replaced(&[WITH_HEADERS, NUMSTAT_ONLY, FORMAT_FULL, FORMAT_FULLER])
    ) {
        let intact = read_numstat("churn.txt", copy.intact.as_bytes());
        let damaged = read_numstat("churn.txt", &copy.bytes);
        let new = damage::new_diagnostics(&intact.diagnostics, &damaged.diagnostics);
        prop_assert!(
            damaged.churn.len() >= intact.churn.len() || !new.is_empty(),
            "{} rows of {} lost with no diagnostic",
            intact.churn.len() - damaged.churn.len(),
            intact.churn.len()
        );
    }
}
