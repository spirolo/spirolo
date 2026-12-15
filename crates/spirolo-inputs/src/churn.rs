//! The churn reader: `git log --numstat --format=` output, the churn input `untested-hotspot`
//! reads (PRD 0005, "Churn input").
//!
//! Each numstat line is `added<TAB>deleted<TAB>path`. Lines are summed per path into one
//! [`Churn`] row, each sum stopping at `u64::MAX`. The binary never runs git; the user
//! supplies this file.

use std::collections::BTreeMap;

use spirolo_model::{Churn, Diagnostic, Severity};

/// What one churn input yields: one row per path, and what could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChurnTable {
    /// One row per path, sorted by path.
    pub churn: Vec<Churn>,
    /// Lines the reader could not use.
    pub diagnostics: Vec<Diagnostic>,
}

/// Read `git log --numstat` output. `path` names the input in diagnostics.
///
/// Reads `git log --numstat` with `--format=` (numstat lines alone), with no `--format`
/// (git's default, `medium`), with `--format=full` and with `--format=fuller`: commit headers,
/// indented messages and blank lines are skipped. Any other line that is not
/// `added<TAB>deleted<TAB>path`, or whose path git quoted and that does not decode, is a
/// `churn_line_unreadable` diagnostic, and the lines around it still count.
///
/// A log has no end marker, so a log cut short reads as a shorter log and nothing says it was
/// cut: a limit of the format. A cut at a line boundary leaves a valid log. A cut inside a line
/// leaves a last line with no newline, which is read as it stands: `4<TAB>2<TAB>src/pr` counts
/// toward the path `src/pr`, and `4<TAB>2` is a `churn_line_unreadable` diagnostic like any
/// other line that is not a numstat line. A missing final newline is not reported, since an
/// editor may leave one off a file written by hand.
#[must_use]
pub fn read_numstat(path: &str, bytes: &[u8]) -> ChurnTable {
    let text = String::from_utf8_lossy(bytes);
    let mut sums: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut diagnostics = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if is_header(line) {
            continue;
        }
        let Some((added, deleted, file)) = numstat_line(line) else {
            let reason = "is not `added<TAB>deleted<TAB>path`";
            diagnostics.push(unreadable(path, index, reason, line));
            continue;
        };
        let Some(file) = new_path(file) else {
            let reason = "has a quoted path that does not decode";
            diagnostics.push(unreadable(path, index, reason, line));
            continue;
        };
        let sum = sums.entry(file).or_default();
        sum.0 = sum.0.saturating_add(added);
        sum.1 = sum.1.saturating_add(deleted);
    }
    ChurnTable {
        churn: sums
            .into_iter()
            .map(|(path, (added, deleted))| Churn {
                path,
                added,
                deleted,
            })
            .collect(),
        diagnostics,
    }
}

/// The `churn_line_unreadable` diagnostic for the line at `index` of the input `path`.
fn unreadable(path: &str, index: usize, reason: &str, line: &str) -> Diagnostic {
    Diagnostic {
        code: "churn_line_unreadable".to_owned(),
        severity: Severity::Warning,
        file: Some(path.to_owned()),
        span: None,
        message: format!("line {} {reason}: `{line}`", index + 1),
    }
}

/// A line `git log --numstat` writes around the numstat lines: blank, a commit header, or an
/// indented message line. The headers are those of the `medium` format (git's default), `full`
/// and `fuller`, as git 2.43.0 writes them.
fn is_header(line: &str) -> bool {
    line.trim().is_empty()
        || line.starts_with("    ")
        || [
            "commit ",
            "Merge:",
            "Author:",
            "AuthorDate:",
            "Date:",
            "Commit:",
            "CommitDate:",
        ]
        .iter()
        .any(|header| line.starts_with(header))
}

/// The counts and the path of one numstat line, or `None` when it is not one. A path holds
/// no tab, since git quotes one as `\t`: a third tab is a line that is not git's, such as two
/// lines run together.
fn numstat_line(line: &str) -> Option<(u64, u64, &str)> {
    let mut fields = line.splitn(3, '\t');
    let added = count(fields.next()?)?;
    let deleted = count(fields.next()?)?;
    let file = fields
        .next()
        .filter(|file| !file.is_empty() && !file.contains('\t'))?;
    Some((added, deleted, file))
}

/// A numstat count: a number, or `-` for a binary file, which adds no lines.
fn count(field: &str) -> Option<u64> {
    if field == "-" {
        Some(0)
    } else {
        field.parse().ok()
    }
}

/// The path a numstat line counts toward: the new side of a rename. Git writes a rename as
/// `prefix{old => new}suffix` when the paths share a prefix or suffix, and as `old => new`
/// otherwise; an empty side (`a/{b => }/c`) leaves a doubled slash, which is collapsed.
/// Braces that close before they open (`a}b{c`) are not a rename group: the path is read as is.
///
/// A path git quotes (see [`quoted`]) is unquoted, and the path counted is read as UTF-8. When
/// either side of a rename needs quotes, git writes both paths whole, `old => new`, and quotes
/// each side that needs it on its own. `None` when a quoted path does not decode, or when the
/// path counted is not UTF-8.
fn new_path(file: &str) -> Option<String> {
    if file.starts_with('"') {
        return match quoted(file)? {
            (path, "") => String::from_utf8(path).ok(),
            (_, rest) => side(rest.strip_prefix(" => ")?),
        };
    }
    // A path git does not quote holds no `"`, so the first ` => "` ends the old side.
    if let Some(at) = file.find(" => \"") {
        return side(&file[at + 4..]);
    }
    if let (Some(open), Some(close)) = (file.find('{'), file.rfind('}')) {
        let group = file.get(open + 1..close);
        if let Some((_, new)) = group.and_then(|group| group.split_once(" => ")) {
            let joined = format!("{}{new}{}", &file[..open], &file[close + 1..]);
            return Some(joined.replace("//", "/"));
        }
    }
    match file.split_once(" => ") {
        Some((_, new)) => Some(new.to_owned()),
        None => Some(file.to_owned()),
    }
}

/// One side of a rename written whole: a path git quoted, or a path as is.
fn side(text: &str) -> Option<String> {
    if !text.starts_with('"') {
        return Some(text.to_owned());
    }
    match quoted(text)? {
        (path, "") => String::from_utf8(path).ok(),
        _ => None,
    }
}

/// The bytes of the path `text` starts with, quoted as git quotes a path that holds a byte above
/// 0x7F, a control character, `"` or `\` (its default `core.quotePath`), and what follows the
/// closing quote. Git's C-style escapes are decoded: `\a \b \t \n \v \f \r \" \\` and `\ooo`,
/// three octal digits for one byte.
fn quoted(text: &str) -> Option<(Vec<u8>, &str)> {
    let mut bytes = Vec::new();
    let mut rest = text.bytes().enumerate().skip(1);
    while let Some((at, byte)) = rest.next() {
        if byte == b'"' {
            return Some((bytes, &text[at + 1..]));
        }
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        let escaped = match rest.next()?.1 {
            b'a' => 0x07,
            b'b' => 0x08,
            b't' => b'\t',
            b'n' => b'\n',
            b'v' => 0x0b,
            b'f' => 0x0c,
            b'r' => b'\r',
            byte @ (b'"' | b'\\') => byte,
            first @ b'0'..=b'7' => {
                let mut value = first - b'0';
                for _ in 0..2 {
                    let (_, digit) = rest
                        .next()
                        .filter(|(_, digit)| matches!(digit, b'0'..=b'7'))?;
                    value = value.checked_mul(8)?.checked_add(digit - b'0')?;
                }
                value
            }
            _ => return None,
        };
        bytes.push(escaped);
    }
    None
}
