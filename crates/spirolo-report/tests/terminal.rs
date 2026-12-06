//! `escape_controls`: the text views print what the analysed project wrote (titles, paths,
//! handler patterns, messages), so a character that would steer the reader's terminal is
//! written as a visible escape instead, and every other character passes as it is.

use spirolo_report::escape_controls;

#[test]
fn a_c0_control_is_written_as_a_visible_escape() {
    assert_eq!(escape_controls("a\u{1b}[31mred"), "a\\u{1b}[31mred");
}

#[test]
fn del_is_written_as_a_visible_escape() {
    assert_eq!(escape_controls("rub\u{7f}out"), "rub\\u{7f}out");
}

#[test]
fn a_c1_control_is_written_as_a_visible_escape() {
    // U+009B is the one-character control sequence introducer.
    assert_eq!(escape_controls("a\u{9b}31mred"), "a\\u{9b}31mred");
}

#[test]
fn each_bidirectional_control_is_written_as_a_visible_escape() {
    let controls = [
        '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}',
        '\u{2068}', '\u{2069}',
    ];
    for control in controls {
        assert_eq!(
            escape_controls(&format!("a{control}b")),
            format!("a\\u{{{:x}}}b", u32::from(control)),
        );
    }
}

#[test]
fn printable_text_passes_unchanged() {
    // Accents, arrows and the neighbours of both bidirectional ranges print as they are;
    // a backslash is not doubled, so a title quoted earlier with `{:?}` reads the same.
    for text in [
        "café → done",
        "\u{2029}\u{2065}\u{206a}\u{202f}",
        "a \"quoted\\n\" title",
    ] {
        assert_eq!(escape_controls(text), text);
    }
}
