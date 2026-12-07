//! Text from the analysed project, made safe to print on a terminal.
//!
//! Test titles, paths, handler patterns and diagnostic messages are written by the project
//! under analysis. The human and agent views print them; a raw ESC in a title would recolour
//! or rewrite the reader's terminal, a bidirectional override would reorder what they read,
//! and a tab or newline would split one agent row into several. The JSON and SARIF views
//! need none of this: serde escapes control characters there.

use std::borrow::Cow;
use std::fmt::Write as _;

/// `text` as the text views print it, with every character that would steer the terminal
/// written as a visible escape.
///
/// Every control character (Unicode category Cc: the C0 controls, DEL and the C1 controls),
/// the two Unicode line separators (U+2028, U+2029: Python's `splitlines` and JavaScript's
/// `/m` end a line there) and every bidirectional control (U+202A to U+202E, U+2066 to
/// U+2069) is written in Rust's `\u{..}` spelling (`\u{1b}`, `\u{9}` for a tab, `\u{202e}`);
/// every other character is unchanged. A backslash is not doubled, so a message that
/// already quoted a title with `{:?}` prints as before. Borrows when there is nothing to
/// escape, which is almost always.
pub fn escape_controls(text: &str) -> Cow<'_, str> {
    if !text.chars().any(steers) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if steers(c) {
            let _ = write!(out, "{}", c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// Whether `c` would act on the terminal rather than print.
const fn steers(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}
