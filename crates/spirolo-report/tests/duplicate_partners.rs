//! The partners a `duplicate-test` row names in the human `check` view: up to three by
//! location, then a count of the rest; none for a row without partners or of another rule.
//!
//! The report crate on hand-built findings, the shape the rule gives a group's first test:
//! one related location per other test of the group.

use std::time::Duration;

use spirolo_model::Model;
use spirolo_rules::{rule_named, Finding, Location, Outcome, RelatedLocation, Rule, Severity};

/// A `duplicate-test` row at `src/a.test.ts:3` whose group has `partners` other tests, the
/// first two in the same file and the rest in `src/b.test.ts`.
fn duplicate(partners: u32) -> Finding {
    Finding {
        rule: "duplicate-test",
        severity: Severity::Warn,
        outcome: Outcome::Finding,
        location: Location {
            file: "src/a.test.ts".to_owned(),
            line: 3,
            column: 1,
        },
        related: (1..=partners)
            .map(|n| RelatedLocation {
                label: "duplicate".to_owned(),
                location: Location {
                    file: if n <= 2 {
                        "src/a.test.ts"
                    } else {
                        "src/b.test.ts"
                    }
                    .to_owned(),
                    line: 10 * n,
                    column: 1,
                },
            })
            .collect(),
        message: format!("adds duplicates {partners} other tests"),
        evidence: Vec::new(),
        explain: "Merge them.".to_owned(),
        anchor: "h1".to_owned(),
        test: None,
        ordinal: 0,
        proposal: None,
    }
}

/// The row of the human view for `finding`, the one line that starts at its location.
fn row(finding: Finding) -> String {
    let ran: Vec<Box<dyn Rule>> = rule_named(finding.rule).into_iter().collect();
    let view = spirolo_report::render_check_human(
        &Model::default(),
        Duration::from_millis(1),
        &ran,
        &[finding],
    );
    view.lines()
        .find(|line| line.starts_with("  src/a.test.ts:3 "))
        .map_or_else(
            || panic!("no row for the finding in:\n{view}"),
            str::to_owned,
        )
}

#[test]
fn a_group_of_three_partners_names_all_three_and_counts_no_rest() {
    assert_eq!(
        row(duplicate(3)),
        "  src/a.test.ts:3 adds duplicates 3 other tests, at :10, :20, src/b.test.ts:30"
    );
}

#[test]
fn a_fourth_partner_is_counted_not_named() {
    assert_eq!(
        row(duplicate(4)),
        "  src/a.test.ts:3 adds duplicates 4 other tests, at :10, :20, src/b.test.ts:30 and 1 more"
    );
}

#[test]
fn a_duplicate_row_with_no_partner_recorded_names_none() {
    assert_eq!(
        row(duplicate(0)),
        "  src/a.test.ts:3 adds duplicates 0 other tests"
    );
}

#[test]
fn the_related_locations_of_another_rule_are_not_named_as_partners() {
    let drift = Finding {
        rule: "handler-drift",
        ..duplicate(2)
    };
    assert_eq!(
        row(drift),
        "  src/a.test.ts:3 adds duplicates 2 other tests"
    );
}
