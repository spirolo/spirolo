//! `escape_controls`: the text views print what the analysed project wrote (titles, paths,
//! handler patterns, messages), so a character that would steer the reader's terminal is
//! written as a visible escape instead, and every other character passes as it is.

use std::time::Duration;

use spirolo_model::{Diagnostic, Model, Severity};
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
fn each_unicode_line_separator_is_written_as_a_visible_escape() {
    // Python's `str.splitlines()` and JavaScript's `/m` end a line at both, so one agent row
    // would read as several.
    assert_eq!(escape_controls("a\u{2028}b"), "a\\u{2028}b");
    assert_eq!(escape_controls("a\u{2029}b"), "a\\u{2029}b");
}

#[test]
fn printable_text_passes_unchanged() {
    // Accents, arrows and the neighbours of the escaped ranges print as they are;
    // a backslash is not doubled, so a title quoted earlier with `{:?}` reads the same.
    for text in [
        "café → done",
        "\u{2027}\u{2065}\u{206a}\u{202f}",
        "a \"quoted\\n\" title",
    ] {
        assert_eq!(escape_controls(text), text);
    }
}

/// A diagnostic with `code` and `severity` whose message holds ESC, a tab and U+202E.
fn diagnostic(code: &str, severity: Severity) -> Diagnostic {
    Diagnostic {
        code: code.to_owned(),
        severity,
        file: None,
        span: None,
        message: format!("{code} at src/p\u{1b}[31m\t\u{202e}q"),
    }
}

#[test]
fn the_check_view_prints_run_notes_and_the_resolution_warning_as_visible_escapes() {
    let model = Model {
        diagnostics: vec![
            diagnostic("spirolorc_ignored", Severity::Warning),
            diagnostic("module_resolution_failed", Severity::Warning),
            diagnostic("tsconfig_unloadable", Severity::Warning),
        ],
        ..Model::default()
    };
    let human = spirolo_report::render_check_human(&model, Duration::ZERO, &[], &[]);
    assert!(!human.contains('\u{1b}'), "raw ESC in:\n{human}");
    for code in [
        "spirolorc_ignored",
        "module_resolution_failed",
        "tsconfig_unloadable",
    ] {
        assert!(
            human.contains(&format!("{code} at src/p\\u{{1b}}[31m\\u{{9}}\\u{{202e}}q")),
            "no escaped {code} line in:\n{human}"
        );
    }
}

#[test]
fn the_baselined_check_view_prints_a_fallen_entry_as_visible_escapes() {
    // The file and rule of a fallen entry come from the baseline file the project committed.
    let diff = spirolo_report::Diff {
        surfaced: Vec::new(),
        fallen: vec![spirolo_report::Fallen {
            file: "src/p\u{1b}[31m\t\u{202e}q.test.ts".to_owned(),
            rule: "weak\u{1b}[0m".to_owned(),
            was: 3,
            now: 1,
        }],
        unmatched: 0,
        total: 1,
    };
    let human = spirolo_report::render_check_human_baselined(
        &Model::default(),
        Duration::ZERO,
        &[],
        &diff,
        false,
    );
    assert!(!human.contains('\u{1b}'), "raw ESC in:\n{human}");
    assert!(
        human.contains(" prune  src/p\\u{1b}[31m\\u{9}\\u{202e}q.test.ts weak\\u{1b}[0m fell"),
        "no escaped prune line in:\n{human}"
    );
}

/// A path holding ESC, a tab and U+202E, and the way the text views print it.
const PATH: &str = "src/p\u{1b}[31m\t\u{202e}q.ts";
const PATH_SHOWN: &str = "src/p\\u{1b}[31m\\u{9}\\u{202e}q.ts";

#[test]
fn the_impact_view_prints_paths_and_diagnostics_as_visible_escapes() {
    let impact = spirolo_rules::Impact {
        changed: vec![PATH.to_owned()],
        selected: vec![
            spirolo_rules::Selected {
                rank: 1,
                file: PATH.to_owned(),
                distance: Some(0),
                paired: false,
                last_failed: false,
                median_ms: None,
            },
            spirolo_rules::Selected {
                rank: 2,
                file: "src/b.ts".to_owned(),
                distance: Some(0),
                paired: false,
                last_failed: false,
                median_ms: None,
            },
        ],
        unreached: vec![PATH.to_owned()],
        diagnostics: vec![diagnostic("runs_unreadable", Severity::Warning)],
    };
    let human = spirolo_report::render_impact_human(&impact, &Model::default());
    assert!(!human.contains('\u{1b}'), "raw ESC in:\n{human}");
    assert!(
        human.contains(&format!("1  {PATH_SHOWN}  changed\n")),
        "no escaped selected row in:\n{human}"
    );
    // The path column is as wide as the path it prints, escapes included.
    assert!(
        human.contains(&format!(
            "2  {:<1$}  changed\n",
            "src/b.ts",
            PATH_SHOWN.len()
        )),
        "plain row not aligned with the escaped one in:\n{human}"
    );
    assert!(
        human.contains(&format!("\n  {PATH_SHOWN}\n")),
        "no escaped unreached row in:\n{human}"
    );
}

#[test]
fn the_hotspots_view_prints_paths_and_diagnostics_as_visible_escapes() {
    let hotspots = spirolo_rules::Hotspots {
        hotspots: vec![
            spirolo_rules::Hotspot {
                file: PATH.to_owned(),
                churn: 2,
                churn_known: true,
                complexity: 3,
                weakness: 0.5,
                referenced: None,
                score: 3.0,
            },
            spirolo_rules::Hotspot {
                file: "src/b.ts".to_owned(),
                churn: 1,
                churn_known: true,
                complexity: 2,
                weakness: 0.5,
                referenced: None,
                score: 1.0,
            },
        ],
        diagnostics: vec![diagnostic("churn_unreadable", Severity::Info)],
    };
    let human = spirolo_report::render_hotspots_human(&hotspots);
    assert!(!human.contains('\u{1b}'), "raw ESC in:\n{human}");
    assert!(
        human.contains(&format!("1  {PATH_SHOWN}  3.00 = 2 × 3 × 0.50\n")),
        "no escaped hotspot row in:\n{human}"
    );
    assert!(
        human.contains(&format!(
            "2  {:<1$}  1.00 = 1 × 2 × 0.50\n",
            "src/b.ts",
            PATH_SHOWN.len()
        )),
        "plain row not aligned with the escaped one in:\n{human}"
    );
}

#[test]
fn the_explain_view_prints_a_finding_as_visible_escapes() {
    let at = |line| spirolo_rules::Location {
        file: PATH.to_owned(),
        line,
        column: 1,
    };
    let finding = spirolo_rules::Finding {
        rule: "duplicate-test",
        severity: spirolo_rules::Severity::Info,
        outcome: spirolo_rules::Outcome::Finding,
        location: at(2),
        related: vec![spirolo_rules::RelatedLocation {
            label: "a\u{1b}[31m\u{202e}".to_owned(),
            location: at(3),
        }],
        message: "a\u{1b}[31m\u{202e} duplicates 1 other test".to_owned(),
        evidence: vec![spirolo_rules::Evidence::new("title", "a\u{1b}[31m\u{202e}")],
        explain: "The test a\u{1b}[31m\u{202e} adds nothing.".to_owned(),
        anchor: "h1".to_owned(),
        test: None,
        ordinal: 0,
        proposal: None,
    };
    let human = spirolo_report::explain_human(&finding);
    assert!(!human.contains('\u{1b}'), "raw ESC in:\n{human}");
    assert!(!human.contains('\u{202e}'), "raw U+202E in:\n{human}");
    for line in [
        format!("duplicate-test  {PATH_SHOWN}:2:1\n"),
        "\na\\u{1b}[31m\\u{202e} duplicates 1 other test\n".to_owned(),
        format!("related  a\\u{{1b}}[31m\\u{{202e}}  {PATH_SHOWN}:3:1\n"),
        "evidence  title  a\\u{1b}[31m\\u{202e}\n".to_owned(),
        "explain  The test a\\u{1b}[31m\\u{202e} adds nothing.\n".to_owned(),
    ] {
        assert!(human.contains(&line), "no line {line:?} in:\n{human}");
    }
}
