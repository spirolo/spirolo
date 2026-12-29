//! The three views of `spirolo impact`: a ranked list for a human, the JSON document for an
//! agent, and the bare paths for a runner's argument list; and the two views of `spirolo
//! impact --hotspots`.

use std::fmt::Write as _;

use spirolo_model::Model;
use spirolo_rules::{Hotspots, Impact};

use crate::terminal::escape_controls;

/// One line per selected test file (rank, path, evidence), then the changed files no test
/// reaches, then what could not be used from the input.
///
/// The files of `model` that could not be read come last, in the words `check` has for them.
pub fn render_impact_human(impact: &Impact, model: &Model) -> String {
    let unread = crate::human::unread(model);
    let mut out = format!(
        "{} test file{} selected for {} changed file{}\n",
        impact.selected.len(),
        plural(impact.selected.len()),
        impact.changed.len(),
        plural(impact.changed.len()),
    );
    let files: Vec<_> = impact
        .selected
        .iter()
        .map(|selected| escape_controls(&selected.file))
        .collect();
    let width = files.iter().map(|file| file.len()).max().unwrap_or(0);
    let rank_width = impact.selected.len().to_string().len();
    for (selected, file) in impact.selected.iter().zip(&files) {
        let mut evidence = Vec::new();
        if selected.distance == Some(0) {
            evidence.push("changed".to_owned());
        }
        if selected.paired {
            evidence.push("paired".to_owned());
        }
        if selected.last_failed {
            evidence.push("last-failed".to_owned());
        }
        if let Some(distance) = selected.distance.filter(|distance| *distance > 0) {
            evidence.push(format!("imports {distance}"));
        }
        if let Some(median) = selected.median_ms {
            evidence.push(format!("median {median} ms"));
        }
        let _ = writeln!(
            out,
            "{:>rank_width$}  {:<width$}  {}",
            selected.rank,
            file,
            evidence.join(", "),
        );
    }
    if !impact.unreached.is_empty() {
        // A file that was not read may be a test file, or import one of these for a test.
        let that_was_read = if unread.is_some() {
            " that was read"
        } else {
            ""
        };
        let _ = writeln!(out, "unreached (no test file{that_was_read} reaches them):");
        for path in &impact.unreached {
            let _ = writeln!(out, "  {}", escape_controls(path));
        }
    }
    for diagnostic in &impact.diagnostics {
        let _ = writeln!(
            out,
            "warning: {} ({})",
            escape_controls(&diagnostic.message),
            diagnostic.code
        );
    }
    if let Some(unread) = unread {
        let _ = write!(out, "{unread}");
    }
    out
}

const fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

/// The JSON document: `{changed, selected: [{rank, file, distance, paired, last_failed,
/// median_ms}], unreached,
/// diagnostics}`, `selected` in rank order and keys sorted at every depth.
///
/// `diagnostics` holds what could not be used from the input and the files of `model` that
/// could not be read.
pub fn impact_to_json(impact: &Impact, model: &Model) -> String {
    let mut diagnostics = impact.diagnostics.clone();
    diagnostics.extend(crate::human::unread(model).map_or_else(Vec::new, |u| u.diagnostics));
    diagnostics.sort();
    let selected: Vec<serde_json::Value> = impact
        .selected
        .iter()
        .map(|selected| {
            serde_json::json!({
                "rank": selected.rank,
                "file": selected.file,
                "distance": selected.distance,
                "paired": selected.paired,
                "last_failed": selected.last_failed,
                "median_ms": selected.median_ms,
            })
        })
        .collect();
    let mut document = serde_json::json!({
        "changed": impact.changed,
        "selected": selected,
        "unreached": impact.unreached,
        "diagnostics": diagnostics,
    });
    crate::canonicalise(&mut document);
    format!("{document:#}\n")
}

/// The selected test files, space-separated on one line, for `vitest run $(…)`; nothing at
/// all when nothing is selected.
///
/// Beside it, for stderr, the warning `check` has for the files of `model` that could not be
/// read, empty when everything was read.
pub fn render_impact_print(impact: &Impact, model: &Model) -> (String, String) {
    let warning = crate::human::unread(model).map_or_else(String::new, |u| u.to_string());
    if impact.selected.is_empty() {
        return (String::new(), warning);
    }
    let files: Vec<&str> = impact.selected.iter().map(|s| s.file.as_str()).collect();
    (format!("{}\n", files.join(" ")), warning)
}

/// `impact --hotspots` for a human: one line per ranked module (rank, path, score, and the
/// churn × complexity × weakness it multiplies), then what the ranking had to guess.
pub fn render_hotspots_human(hotspots: &Hotspots) -> String {
    let count = hotspots.hotspots.len();
    let mut out = format!(
        "{count} hotspot{} (score = churn × complexity × weakness)\n",
        plural(count)
    );
    let files: Vec<_> = hotspots
        .hotspots
        .iter()
        .map(|hotspot| escape_controls(&hotspot.file))
        .collect();
    let width = files.iter().map(|file| file.len()).max().unwrap_or(0);
    let rank_width = count.to_string().len();
    for (index, (hotspot, file)) in hotspots.hotspots.iter().zip(&files).enumerate() {
        let _ = writeln!(
            out,
            "{:>rank_width$}  {:<width$}  {:.2} = {} × {} × {:.2}",
            index + 1,
            file,
            hotspot.score,
            hotspot.churn,
            hotspot.complexity,
            hotspot.weakness,
        );
    }
    for diagnostic in &hotspots.diagnostics {
        let _ = writeln!(
            out,
            "note: {} ({})",
            escape_controls(&diagnostic.message),
            diagnostic.code
        );
    }
    out
}

/// `impact --hotspots --format json`, in rank order.
///
/// `{hotspots: [{rank, file, churn, complexity, weakness, score}], diagnostics}`, with
/// `weakness` and `score` rounded to two decimals as the finding's evidence prints them and
/// keys sorted at every depth.
pub fn hotspots_to_json(hotspots: &Hotspots) -> String {
    let rows: Vec<serde_json::Value> = hotspots
        .hotspots
        .iter()
        .enumerate()
        .map(|(index, hotspot)| {
            serde_json::json!({
                "rank": index + 1,
                "file": hotspot.file,
                "churn": hotspot.churn,
                "complexity": hotspot.complexity,
                "weakness": hundredths(hotspot.weakness),
                "score": hundredths(hotspot.score),
            })
        })
        .collect();
    let mut document = serde_json::json!({
        "hotspots": rows,
        "diagnostics": hotspots.diagnostics,
    });
    crate::canonicalise(&mut document);
    format!("{document:#}\n")
}

/// `value` rounded to two decimals.
fn hundredths(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}
