//! A deterministic GitHub job summary over the embedded status and check findings.

use std::fmt::Write as _;

use spirolo_model::Model;
use spirolo_rules::{status, Finding};

use crate::terminal::escape_controls;

/// Render a job summary: the files the run could not read when there are some, measured rule
/// status, proven findings, then collapsed info.
///
/// The summary prints no health grade. When files were not read and the others hold no test,
/// it says there is none and why, as the human report does, so an empty findings table is not
/// taken for a clean run.
/// Findings of unproven rules stay in the info section even under a severity override.
/// The caller supplies the same (possibly baselined) findings as the JSON surface.
pub fn render_check_markdown(model: &Model, findings: &[Finding]) -> String {
    let mut out = String::from("# Spirolo\n\n");
    write_unread(&mut out, model);
    out.push_str("## Rule status\n\n");
    let entries = &status::table().entries;
    let _ = writeln!(
        out,
        "<details>\n<summary>Measured on {} projects</summary>\n\n{}\n\n</details>\n",
        entries.len(),
        cell(&entries.join(", "))
    );
    out.push_str("| Rule | Status | Precision | 95% interval |\n| --- | --- | --- | --- |\n");
    for (rule, row) in &status::table().rules {
        let verdict = row.carried.as_ref().map_or_else(
            || row.verdict.name().to_owned(),
            |milestone| format!("{}, carried to {milestone}", row.verdict.name()),
        );
        let precision = row
            .precision
            .map_or_else(|| "—".into(), |p| format!("{p:.3}"));
        let interval = row.interval.map_or_else(
            || "—".into(),
            |[low, high]| format!("[{low:.3}, {high:.3}]"),
        );
        let _ = writeln!(
            out,
            "| {} | {} | {precision} | {interval} |",
            cell(rule),
            cell(&verdict)
        );
    }

    out.push_str("\n## Proven findings\n\n");
    let (proven, info): (Vec<_>, Vec<_>) = findings.iter().partition(|f| status::is_proven(f.rule));
    write_findings(&mut out, &proven);
    let _ = write!(
        out,
        "\n<details>\n<summary>Info ({})</summary>\n\n",
        info.len()
    );
    write_rule_counts(&mut out, &info);
    let shown = info.len().min(INFO_ROW_CAP);
    write_findings(&mut out, &info[..shown]);
    if info.len() > shown {
        let _ = writeln!(
            out,
            "\n{} more info rows not shown; `spirolo check --format json` lists every one.",
            info.len() - shown
        );
    }
    out.push_str("\n</details>\n");
    out
}

/// The files and directories the run could not read, before anything the summary says about
/// the others: why there is no grade when there is none, how many of how many, then a table
/// of the first ones with the line and the reason, then a count of the rest. Nothing when
/// everything was read.
fn write_unread(out: &mut String, model: &Model) {
    let Some(unread) = crate::human::unread(model) else {
        return;
    };
    if let Some(why) = unread.not_graded {
        let _ = writeln!(out, "Health not graded: {why}.\n");
    }
    let _ = writeln!(out, "{}.\n", unread.count);
    out.push_str("| File | Reason |\n| --- | --- |\n");
    for (path, why) in unread.named {
        let line = why
            .and_then(|diagnostic| diagnostic.span)
            .map_or_else(String::new, |span| format!(":{}", span.line));
        let reason = why.map_or("the file could not be read", |diagnostic| {
            diagnostic.message.as_str()
        });
        let _ = writeln!(
            out,
            "| {}{line} | {} |",
            cell(&escape_controls(path)),
            cell(&escape_controls(reason)),
        );
    }
    out.push('\n');
    if let Some(rest) = unread.rest {
        let _ = writeln!(out, "{rest}\n");
    }
}

/// The most info rows the summary prints. GitHub refuses a step summary over 1 MiB, and a
/// large monorepo has thousands of advisory rows: the per-rule counts above the table keep
/// the whole picture, the table a readable sample, and the JSON every row.
const INFO_ROW_CAP: usize = 500;

/// One `rule: count` line per rule among `findings`, in rule order with its rule status, so a
/// capped table still says how many rows each rule produced.
fn write_rule_counts(out: &mut String, findings: &[&Finding]) {
    if findings.is_empty() {
        return;
    }
    let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for finding in findings {
        *counts.entry(finding.rule).or_default() += 1;
    }
    out.push_str("| Rule | Status | Rows |\n| --- | --- | ---: |\n");
    for (rule, count) in counts {
        let _ = writeln!(
            out,
            "| {} | {} | {count} |",
            cell(rule),
            crate::findings::rule_status(rule)
        );
    }
    out.push('\n');
}

/// The findings table: one row per finding, its rule status beside its rule.
fn write_findings(out: &mut String, findings: &[&Finding]) {
    if findings.is_empty() {
        out.push_str("None.\n");
        return;
    }
    out.push_str(
        "| Rule | Status | Severity | Outcome | Location | Message |\n| --- | --- | --- | --- | --- | --- |\n",
    );
    for f in findings {
        let location = if f.location.file.is_empty() {
            "project".to_owned()
        } else {
            format!("{}:{}", f.location.file, f.location.line)
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} |",
            cell(f.rule),
            crate::findings::rule_status(f.rule),
            f.severity.name(),
            crate::findings::outcome_token(f.outcome),
            cell(&location),
            cell(&f.message),
        );
    }
}

/// Keep source-controlled text literal and within one Markdown table cell.
fn cell(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('|', "&#124;")
        .replace('`', "&#96;")
        .replace('[', "&#91;")
        .replace(']', "&#93;")
        .replace('\\', "&#92;")
        .replace('*', "&#42;")
        .replace('_', "&#95;")
        .replace("\r\n", "<br>")
        .replace(['\r', '\n'], "<br>")
}

#[cfg(test)]
mod tests {
    #[test]
    fn table_cells_keep_literal_text_inside_one_cell() {
        assert_eq!(
            super::cell("50% | `test` [x] \\ *bold* _name_ <details>\r\nnext::line"),
            "50% &#124; &#96;test&#96; &#91;x&#93; &#92; &#42;bold&#42; &#95;name&#95; &lt;details&gt;<br>next::line"
        );
    }
}
