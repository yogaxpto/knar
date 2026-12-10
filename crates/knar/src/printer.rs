//! The report: text, JSON, GitHub Actions annotations and concise.
//!
//! `concise` is `text` today (the text report has no code frame), so both share one
//! implementation; the two stay separate formats so that `text` can grow a frame later.

use std::io::{self, BufWriter, Write};

use anyhow::{Context, Result};
use knar_diagnostics::{Applicability, Location};
use serde::Serialize;

use crate::args::OutputFormat;
use crate::check::{Finding, FindingEdit, FindingFix};

/// What the text report says besides the findings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    /// Fixes applied by `--fix`.
    pub fixed: usize,
    /// `--unsafe-fixes` is on: unsafe fixes count as fixable.
    pub unsafe_fixes: bool,
    /// A path or file could not be checked: the text report then never claims that
    /// all checks passed.
    pub had_errors: bool,
}

/// Prints the report to stdout. A closed stdout (`knar check | head`) ends
/// the report quietly.
pub fn print(format: OutputFormat, findings: &[Finding], summary: &Summary) -> Result<()> {
    write_stdout(|out| match format {
        OutputFormat::Text | OutputFormat::Concise => print_text(out, findings, summary),
        OutputFormat::Json => print_json(out, findings),
        OutputFormat::Github => print_github(out, findings),
    })
}

/// Prints each diff of `--diff` to stdout, one empty line after each.
pub fn print_diffs(diffs: &[String]) -> Result<()> {
    write_stdout(|out| {
        for diff in diffs {
            write!(out, "{diff}")?;
            writeln!(out)?;
        }
        Ok(())
    })
}

/// Writes to stdout through a buffer; a closed stdout ends quietly.
pub(crate) fn write_stdout(
    write: impl FnOnce(&mut BufWriter<io::StdoutLock<'static>>) -> io::Result<()>,
) -> Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    let written = write(&mut out).and_then(|()| out.flush());
    match written {
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other.context("Failed to write the report"),
    }
}

/// Whether `--fix` would apply the fix of a finding.
fn is_fixable(finding: &Finding, unsafe_fixes: bool) -> bool {
    finding
        .fix
        .as_ref()
        .is_some_and(|fix| match fix.applicability {
            Applicability::Safe => true,
            Applicability::Unsafe => unsafe_fixes,
            Applicability::DisplayOnly => false,
        })
}

/// How many findings have an unsafe fix that stays hidden because `--unsafe-fixes` is off.
/// The one count behind the text hint and the `--diff` summary.
pub fn hidden_fixes(findings: &[Finding], unsafe_fixes: bool) -> usize {
    if unsafe_fixes {
        return 0;
    }
    findings
        .iter()
        .filter(|finding| {
            finding
                .fix
                .as_ref()
                .is_some_and(|fix| fix.applicability == Applicability::Unsafe)
        })
        .count()
}

/// `fix` or `fixes`, by count.
fn fixes_noun(count: usize) -> &'static str {
    if count == 1 { "fix" } else { "fixes" }
}

/// The stderr line of `--diff`: `fixed` errors the diff fixes, `hidden` more fixes behind
/// `--unsafe-fixes`. `None` when there is nothing to say.
pub fn diff_summary(fixed: usize, hidden: usize) -> Option<String> {
    let plural = if fixed == 1 { "" } else { "s" };
    match (fixed, hidden) {
        (0, 0) => None,
        (_, 0) => Some(format!("Would fix {fixed} error{plural}.")),
        (0, _) => Some(format!(
            "No errors would be fixed ({hidden} {} available with `--unsafe-fixes`).",
            fixes_noun(hidden)
        )),
        (_, _) => Some(format!(
            "Would fix {fixed} error{plural} ({hidden} additional {} available with `--unsafe-fixes`).",
            fixes_noun(hidden)
        )),
    }
}

fn print_text(out: &mut impl Write, findings: &[Finding], summary: &Summary) -> io::Result<()> {
    if findings.is_empty() && summary.fixed == 0 {
        if !summary.had_errors {
            writeln!(out, "All checks passed!")?;
        }
        return Ok(());
    }
    let mut fixable = 0;
    for finding in findings {
        let (row, column) = (finding.start.row, finding.start.column);
        match finding.code {
            Some(code) => {
                let marker = if is_fixable(finding, summary.unsafe_fixes) {
                    fixable += 1;
                    " [*]"
                } else {
                    ""
                };
                writeln!(
                    out,
                    "{}:{row}:{column}: {code}{marker} {}",
                    finding.path, finding.message
                )?;
            }
            None => writeln!(
                out,
                "{}:{row}:{column}: SyntaxError: {}",
                finding.path, finding.message
            )?,
        }
    }
    let remaining = findings.len();
    let count = remaining + summary.fixed;
    let plural = if count == 1 { "" } else { "s" };
    if summary.fixed > 0 {
        writeln!(
            out,
            "Found {count} error{plural} ({} fixed, {remaining} remaining).",
            summary.fixed
        )?;
    } else {
        writeln!(out, "Found {count} error{plural}.")?;
    }
    let hidden = hidden_fixes(findings, summary.unsafe_fixes);
    let hidden_note = format!(
        "{hidden} hidden {} can be enabled with the `--unsafe-fixes` option",
        fixes_noun(hidden)
    );
    match (fixable, hidden) {
        (0, 0) => {}
        (_, 0) => writeln!(out, "[*] {fixable} fixable with the `--fix` option.")?,
        (0, _) => writeln!(out, "No fixes available ({hidden_note}).")?,
        (_, _) => writeln!(
            out,
            "[*] {fixable} fixable with the `--fix` option ({hidden_note})."
        )?,
    }
    Ok(())
}

/// Escapes the data of a workflow command (the text after `::`).
fn escape_data(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// Escapes a property value of a workflow command (`title`, `file`).
fn escape_property(value: &str) -> String {
    escape_data(value).replace(':', "%3A").replace(',', "%2C")
}

/// One `::error` annotation per finding; nothing when there are none.
fn print_github(out: &mut impl Write, findings: &[Finding]) -> io::Result<()> {
    for finding in findings {
        let (row, column) = (finding.start.row, finding.start.column);
        let (end_row, end_column) = (finding.end.row, finding.end.column);
        let (title, message) = match finding.code {
            Some(code) => (
                format!("knar ({code})"),
                format!(
                    "{}:{row}:{column}: {code} {}",
                    finding.path, finding.message
                ),
            ),
            None => (
                "knar (syntax error)".to_string(),
                format!(
                    "{}:{row}:{column}: SyntaxError: {}",
                    finding.path, finding.message
                ),
            ),
        };
        writeln!(
            out,
            "::error title={},file={},line={row},col={column},endLine={end_row},endColumn={end_column}::{}",
            escape_property(&title),
            escape_property(&finding.path),
            escape_data(&message),
        )?;
    }
    Ok(())
}

#[derive(Serialize)]
struct JsonLocation {
    row: usize,
    column: usize,
}

impl From<Location> for JsonLocation {
    fn from(location: Location) -> Self {
        Self {
            row: location.row,
            column: location.column,
        }
    }
}

#[derive(Serialize)]
struct JsonDiagnostic<'a> {
    code: Option<&'a str>,
    message: &'a str,
    filename: &'a str,
    location: JsonLocation,
    end_location: JsonLocation,
    fix: Option<JsonFix<'a>>,
}

#[derive(Serialize)]
struct JsonFix<'a> {
    applicability: &'static str,
    message: Option<&'a str>,
    edits: Vec<JsonEdit<'a>>,
}

#[derive(Serialize)]
struct JsonEdit<'a> {
    content: &'a str,
    location: JsonLocation,
    end_location: JsonLocation,
}

impl<'a> From<&'a FindingFix> for JsonFix<'a> {
    fn from(fix: &'a FindingFix) -> Self {
        Self {
            applicability: match fix.applicability {
                Applicability::Safe => "safe",
                Applicability::Unsafe => "unsafe",
                Applicability::DisplayOnly => "display-only",
            },
            message: fix.message.as_deref(),
            edits: fix.edits.iter().map(JsonEdit::from).collect(),
        }
    }
}

impl<'a> From<&'a FindingEdit> for JsonEdit<'a> {
    fn from(edit: &'a FindingEdit) -> Self {
        Self {
            content: &edit.content,
            location: edit.location.into(),
            end_location: edit.end_location.into(),
        }
    }
}

fn print_json(out: &mut impl Write, findings: &[Finding]) -> io::Result<()> {
    let items: Vec<JsonDiagnostic> = findings
        .iter()
        .map(|finding| JsonDiagnostic {
            code: finding.code,
            message: &finding.message,
            filename: &finding.path,
            location: finding.start.into(),
            end_location: finding.end.into(),
            fix: finding.fix.as_ref().map(JsonFix::from),
        })
        .collect();
    serde_json::to_writer_pretty(&mut *out, &items)?;
    writeln!(out)
}

#[cfg(test)]
mod tests {
    use knar_diagnostics::{Applicability, Location};
    use serde_json::{Value, json};

    use super::{Summary, escape_data, escape_property, print_github, print_json, print_text};
    use crate::check::{Finding, FindingEdit, FindingFix};

    const HINT: &str = "[*] 1 fixable with the `--fix` option.\n";
    const HINT_HIDDEN_ONE: &str = "[*] 1 fixable with the `--fix` option \
        (1 hidden fix can be enabled with the `--unsafe-fixes` option).\n";
    const NO_FIXES_ONE: &str = "No fixes available \
        (1 hidden fix can be enabled with the `--unsafe-fixes` option).\n";

    fn at(row: usize, column: usize) -> Location {
        Location { row, column }
    }

    fn edit(content: &str, start: Location, end: Location) -> FindingEdit {
        FindingEdit {
            content: content.to_string(),
            location: start,
            end_location: end,
        }
    }

    fn fix(applicability: Applicability, message: Option<&str>) -> FindingFix {
        FindingFix {
            applicability,
            message: message.map(str::to_string),
            edits: vec![
                edit("match status:\n", at(1, 1), at(1, 18)),
                edit("", at(3, 5), at(3, 9)),
            ],
        }
    }

    fn rule_finding(fix: Option<FindingFix>) -> Finding {
        Finding {
            path: "a.py".to_string(),
            start: at(1, 1),
            end: at(1, 18),
            code: Some("KNR001"),
            message: "Convert `if`/`elif` chain on `status` to `match`".to_string(),
            fix,
        }
    }

    fn syntax_error() -> Finding {
        Finding {
            path: "b.py".to_string(),
            start: at(3, 8),
            end: at(3, 9),
            code: None,
            message: "Expected an expression".to_string(),
            fix: None,
        }
    }

    fn text(findings: &[Finding]) -> String {
        text_with(findings, Summary::default())
    }

    fn text_with(findings: &[Finding], summary: Summary) -> String {
        let mut out = Vec::new();
        print_text(&mut out, findings, &summary).expect("writing to a Vec succeeds");
        String::from_utf8(out).expect("the report is UTF-8")
    }

    fn fixed(count: usize) -> Summary {
        Summary {
            fixed: count,
            ..Summary::default()
        }
    }

    fn unsafe_fixes() -> Summary {
        Summary {
            unsafe_fixes: true,
            ..Summary::default()
        }
    }

    fn json_raw(findings: &[Finding]) -> String {
        let mut out = Vec::new();
        print_json(&mut out, findings).expect("writing to a Vec succeeds");
        String::from_utf8(out).expect("the report is UTF-8")
    }

    fn json_items(findings: &[Finding]) -> Vec<Value> {
        match serde_json::from_str(&json_raw(findings)).expect("the report is valid JSON") {
            Value::Array(items) => items,
            other => panic!("expected a JSON array, got {other}"),
        }
    }

    // Text

    #[test]
    fn text_marks_a_safe_fix_with_a_star() {
        let report = text(&[rule_finding(Some(fix(Applicability::Safe, None)))]);
        assert_eq!(
            report,
            format!(
                "a.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n\
                 Found 1 error.\n{HINT}"
            )
        );
    }

    #[test]
    fn text_does_not_mark_an_unsafe_fix() {
        let report = text(&[rule_finding(Some(fix(Applicability::Unsafe, None)))]);
        assert_eq!(
            report,
            format!(
                "a.py:1:1: KNR001 Convert `if`/`elif` chain on `status` to `match`\n\
                 Found 1 error.\n{NO_FIXES_ONE}"
            )
        );
    }

    #[test]
    fn text_does_not_mark_a_display_only_fix() {
        let report = text(&[rule_finding(Some(fix(Applicability::DisplayOnly, None)))]);
        assert_eq!(
            report,
            "a.py:1:1: KNR001 Convert `if`/`elif` chain on `status` to `match`\nFound 1 error.\n"
        );
    }

    #[test]
    fn text_does_not_mark_a_finding_without_a_fix() {
        let report = text(&[rule_finding(None)]);
        assert_eq!(
            report,
            "a.py:1:1: KNR001 Convert `if`/`elif` chain on `status` to `match`\nFound 1 error.\n"
        );
    }

    #[test]
    fn text_prints_a_syntax_error_unchanged() {
        let report = text(&[syntax_error()]);
        assert_eq!(
            report,
            "b.py:3:8: SyntaxError: Expected an expression\nFound 1 error.\n"
        );
    }

    #[test]
    fn text_mixes_rule_and_syntax_findings_and_counts_them() {
        let report = text(&[
            rule_finding(Some(fix(Applicability::Safe, Some("Convert to `match`")))),
            syntax_error(),
        ]);
        assert_eq!(
            report,
            format!(
                "a.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n\
                 b.py:3:8: SyntaxError: Expected an expression\n\
                 Found 2 errors.\n{HINT}"
            )
        );
    }

    // The hint line

    #[test]
    fn text_prints_the_hint_after_the_count_of_the_fixable_findings() {
        let report = text(&[
            rule_finding(Some(fix(Applicability::Safe, None))),
            rule_finding(Some(fix(Applicability::Safe, None))),
        ]);
        assert!(
            report.ends_with("Found 2 errors.\n[*] 2 fixable with the `--fix` option.\n"),
            "{report}"
        );
    }

    #[test]
    fn text_hint_counts_only_the_fixable_findings() {
        let report = text(&[
            rule_finding(Some(fix(Applicability::Safe, None))),
            rule_finding(Some(fix(Applicability::DisplayOnly, None))),
            rule_finding(None),
            syntax_error(),
        ]);
        assert!(
            report.ends_with(&format!("Found 4 errors.\n{HINT}")),
            "{report}"
        );
    }

    #[test]
    fn text_has_no_hint_when_nothing_is_fixable() {
        let report = text(&[
            rule_finding(Some(fix(Applicability::DisplayOnly, None))),
            rule_finding(None),
            syntax_error(),
        ]);
        assert!(!report.contains("fixable"), "{report}");
        assert!(!report.contains("[*]"), "{report}");
        assert!(!report.contains("hidden"), "{report}");
        assert!(!report.contains("No fixes available"), "{report}");
        assert!(report.ends_with("Found 3 errors.\n"), "{report}");
    }

    #[test]
    fn text_has_no_hint_for_a_clean_report() {
        assert_eq!(text(&[]), "All checks passed!\n");
    }

    // Unsafe fixes

    #[test]
    fn text_marks_and_counts_an_unsafe_fix_when_unsafe_fixes_are_enabled() {
        let report = text_with(
            &[rule_finding(Some(fix(Applicability::Unsafe, None)))],
            unsafe_fixes(),
        );
        assert_eq!(
            report,
            format!(
                "a.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n\
                 Found 1 error.\n{HINT}"
            )
        );
    }

    #[test]
    fn text_still_does_not_mark_a_display_only_fix_when_unsafe_fixes_are_enabled() {
        let report = text_with(
            &[rule_finding(Some(fix(Applicability::DisplayOnly, None)))],
            unsafe_fixes(),
        );
        assert_eq!(
            report,
            "a.py:1:1: KNR001 Convert `if`/`elif` chain on `status` to `match`\nFound 1 error.\n"
        );
    }

    #[test]
    fn text_counts_safe_and_unsafe_fixes_together_when_unsafe_fixes_are_enabled() {
        let report = text_with(
            &[
                rule_finding(Some(fix(Applicability::Safe, None))),
                rule_finding(Some(fix(Applicability::Unsafe, None))),
            ],
            unsafe_fixes(),
        );
        assert!(
            report.ends_with("Found 2 errors.\n[*] 2 fixable with the `--fix` option.\n"),
            "{report}"
        );
    }

    // Hidden fixes: findings whose unsafe fix needs `--unsafe-fixes`

    fn chain_finding(fix: Option<FindingFix>) -> Finding {
        Finding {
            code: Some("KNR002"),
            message: "Convert `isinstance` chain on `value` to `match`".to_string(),
            ..rule_finding(fix)
        }
    }

    #[test]
    fn text_hint_names_the_hidden_fix_beside_the_fixable_count() {
        let report = text(&[
            chain_finding(Some(fix(Applicability::Safe, None))),
            chain_finding(Some(fix(Applicability::Unsafe, None))),
        ]);
        assert_eq!(
            report,
            format!(
                "a.py:1:1: KNR002 [*] Convert `isinstance` chain on `value` to `match`\n\
                 a.py:1:1: KNR002 Convert `isinstance` chain on `value` to `match`\n\
                 Found 2 errors.\n{HINT_HIDDEN_ONE}"
            )
        );
    }

    #[test]
    fn text_hint_says_fixes_in_the_plural_for_several_hidden_fixes() {
        let report = text(&[
            chain_finding(Some(fix(Applicability::Safe, None))),
            chain_finding(Some(fix(Applicability::Unsafe, None))),
            chain_finding(Some(fix(Applicability::Unsafe, None))),
        ]);
        assert!(
            report.ends_with(
                "Found 3 errors.\n[*] 1 fixable with the `--fix` option \
                 (2 hidden fixes can be enabled with the `--unsafe-fixes` option).\n"
            ),
            "{report}"
        );
    }

    #[test]
    fn text_hint_counts_both_the_fixable_and_the_hidden_findings() {
        let report = text(&[
            chain_finding(Some(fix(Applicability::Safe, None))),
            chain_finding(Some(fix(Applicability::Safe, None))),
            chain_finding(Some(fix(Applicability::Unsafe, None))),
            chain_finding(Some(fix(Applicability::DisplayOnly, None))),
            chain_finding(None),
            syntax_error(),
        ]);
        assert!(
            report.ends_with(
                "Found 6 errors.\n[*] 2 fixable with the `--fix` option \
                 (1 hidden fix can be enabled with the `--unsafe-fixes` option).\n"
            ),
            "{report}"
        );
    }

    #[test]
    fn text_says_no_fixes_available_when_only_unsafe_fixes_exist() {
        let report = text(&[chain_finding(Some(fix(Applicability::Unsafe, None)))]);
        assert_eq!(
            report,
            format!(
                "a.py:1:1: KNR002 Convert `isinstance` chain on `value` to `match`\n\
                 Found 1 error.\n{NO_FIXES_ONE}"
            )
        );
    }

    #[test]
    fn text_no_fixes_available_says_fixes_in_the_plural_for_several_hidden_fixes() {
        let report = text(&[
            chain_finding(Some(fix(Applicability::Unsafe, None))),
            chain_finding(Some(fix(Applicability::Unsafe, None))),
        ]);
        assert!(
            report.ends_with(
                "Found 2 errors.\nNo fixes available \
                 (2 hidden fixes can be enabled with the `--unsafe-fixes` option).\n"
            ),
            "{report}"
        );
    }

    #[test]
    fn text_no_fixes_available_counts_only_the_unsafe_fixes() {
        let report = text(&[
            chain_finding(Some(fix(Applicability::Unsafe, None))),
            chain_finding(Some(fix(Applicability::DisplayOnly, None))),
            chain_finding(None),
            syntax_error(),
        ]);
        assert!(
            report.ends_with(&format!("Found 4 errors.\n{NO_FIXES_ONE}")),
            "{report}"
        );
    }

    #[test]
    fn text_with_unsafe_fixes_enabled_has_no_hidden_count() {
        let report = text_with(
            &[
                chain_finding(Some(fix(Applicability::Safe, None))),
                chain_finding(Some(fix(Applicability::Unsafe, None))),
                chain_finding(Some(fix(Applicability::Unsafe, None))),
            ],
            unsafe_fixes(),
        );
        assert_eq!(
            report,
            "a.py:1:1: KNR002 [*] Convert `isinstance` chain on `value` to `match`\n\
             a.py:1:1: KNR002 [*] Convert `isinstance` chain on `value` to `match`\n\
             a.py:1:1: KNR002 [*] Convert `isinstance` chain on `value` to `match`\n\
             Found 3 errors.\n\
             [*] 3 fixable with the `--fix` option.\n"
        );
    }

    #[test]
    fn text_with_unsafe_fixes_enabled_never_says_no_fixes_available() {
        let report = text_with(
            &[
                chain_finding(Some(fix(Applicability::DisplayOnly, None))),
                chain_finding(None),
            ],
            unsafe_fixes(),
        );
        assert_eq!(
            report,
            "a.py:1:1: KNR002 Convert `isinstance` chain on `value` to `match`\n\
             a.py:1:1: KNR002 Convert `isinstance` chain on `value` to `match`\n\
             Found 2 errors.\n"
        );
    }

    #[test]
    fn fix_summary_is_followed_by_the_hidden_hint_counting_the_remaining_findings() {
        // One unsafe finding is left after `--fix` fixed two others.
        let report = text_with(
            &[chain_finding(Some(fix(Applicability::Unsafe, None)))],
            fixed(2),
        );
        assert_eq!(
            report,
            format!(
                "a.py:1:1: KNR002 Convert `isinstance` chain on `value` to `match`\n\
                 Found 3 errors (2 fixed, 1 remaining).\n{NO_FIXES_ONE}"
            )
        );
    }

    #[test]
    fn fix_summary_hint_counts_the_remaining_fixable_and_hidden_findings() {
        let report = text_with(
            &[
                chain_finding(Some(fix(Applicability::Safe, None))),
                chain_finding(Some(fix(Applicability::Unsafe, None))),
                chain_finding(Some(fix(Applicability::Unsafe, None))),
            ],
            fixed(4),
        );
        assert!(
            report.ends_with(
                "Found 7 errors (4 fixed, 3 remaining).\n\
                 [*] 1 fixable with the `--fix` option \
                 (2 hidden fixes can be enabled with the `--unsafe-fixes` option).\n"
            ),
            "{report}"
        );
    }

    #[test]
    fn fix_summary_with_unsafe_fixes_enabled_has_no_hidden_count() {
        let summary = Summary {
            fixed: 1,
            unsafe_fixes: true,
            ..Summary::default()
        };
        let report = text_with(
            &[chain_finding(Some(fix(Applicability::Unsafe, None)))],
            summary,
        );
        assert_eq!(
            report,
            format!(
                "a.py:1:1: KNR002 [*] Convert `isinstance` chain on `value` to `match`\n\
                 Found 2 errors (1 fixed, 1 remaining).\n{HINT}"
            )
        );
    }

    #[test]
    fn fix_summary_with_everything_fixed_has_no_hidden_hint() {
        assert_eq!(
            text_with(&[], fixed(2)),
            "Found 2 errors (2 fixed, 0 remaining).\n"
        );
    }

    // The `--fix` summary

    #[test]
    fn fix_summary_names_the_fixed_and_the_remaining_counts() {
        let report = text_with(&[rule_finding(None)], fixed(2));
        assert!(
            report.ends_with("Found 3 errors (2 fixed, 1 remaining).\n"),
            "{report}"
        );
    }

    #[test]
    fn fix_summary_lists_the_remaining_findings_before_the_summary() {
        let report = text_with(
            &[rule_finding(Some(fix(Applicability::DisplayOnly, None)))],
            fixed(2),
        );
        assert_eq!(
            report,
            "a.py:1:1: KNR001 Convert `if`/`elif` chain on `status` to `match`\n\
             Found 3 errors (2 fixed, 1 remaining).\n"
        );
    }

    #[test]
    fn fix_summary_with_everything_fixed_says_zero_remaining_in_the_singular() {
        assert_eq!(
            text_with(&[], fixed(1)),
            "Found 1 error (1 fixed, 0 remaining).\n"
        );
    }

    #[test]
    fn fix_summary_with_everything_fixed_is_plural_on_the_total() {
        assert_eq!(
            text_with(&[], fixed(2)),
            "Found 2 errors (2 fixed, 0 remaining).\n"
        );
    }

    #[test]
    fn fix_summary_is_plural_on_the_total_not_on_the_remaining() {
        let report = text_with(&[syntax_error()], fixed(1));
        assert!(
            report.ends_with("Found 2 errors (1 fixed, 1 remaining).\n"),
            "{report}"
        );
    }

    #[test]
    fn nothing_fixed_keeps_the_plain_summary_and_the_clean_message() {
        assert_eq!(text_with(&[], fixed(0)), "All checks passed!\n");
        assert_eq!(
            text_with(&[syntax_error()], fixed(0)),
            "b.py:3:8: SyntaxError: Expected an expression\nFound 1 error.\n"
        );
    }

    #[test]
    fn fix_summary_is_followed_by_the_hint_when_a_remaining_finding_is_fixable() {
        // What is left after the loop stopped at its round limit.
        let report = text_with(
            &[rule_finding(Some(fix(Applicability::Safe, None)))],
            fixed(10),
        );
        assert!(
            report.ends_with(&format!("Found 11 errors (10 fixed, 1 remaining).\n{HINT}")),
            "{report}"
        );
    }

    #[test]
    fn a_run_with_errors_never_claims_all_checks_passed() {
        let summary = Summary {
            had_errors: true,
            ..Summary::default()
        };
        assert_eq!(text_with(&[], summary), "");
    }

    // GitHub

    #[test]
    fn github_data_escapes_percent_and_line_breaks_only() {
        assert_eq!(escape_data("a%b\r\nc:d,e"), "a%25b%0D%0Ac:d,e");
    }

    #[test]
    fn github_property_also_escapes_colon_and_comma() {
        assert_eq!(escape_property("a%b\r\nc:d,e"), "a%25b%0D%0Ac%3Ad%2Ce");
    }

    #[test]
    fn github_annotates_a_rule_finding_and_a_syntax_error() {
        let mut out = Vec::new();
        print_github(&mut out, &[rule_finding(None), syntax_error()]).expect("writes");
        assert_eq!(
            String::from_utf8(out).expect("UTF-8"),
            "::error title=knar (KNR001),file=a.py,line=1,col=1,endLine=1,endColumn=18\
             ::a.py:1:1: KNR001 Convert `if`/`elif` chain on `status` to `match`\n\
             ::error title=knar (syntax error),file=b.py,line=3,col=8,endLine=3,endColumn=9\
             ::b.py:3:8: SyntaxError: Expected an expression\n"
        );
    }

    #[test]
    fn github_prints_nothing_without_findings() {
        let mut out = Vec::new();
        print_github(&mut out, &[]).expect("writes");
        assert!(out.is_empty());
    }

    // Json

    #[test]
    fn json_fix_is_null_without_a_fix() {
        let items = json_items(&[rule_finding(None)]);
        assert_eq!(
            items,
            vec![json!({
                "code": "KNR001",
                "message": "Convert `if`/`elif` chain on `status` to `match`",
                "filename": "a.py",
                "location": {"row": 1, "column": 1},
                "end_location": {"row": 1, "column": 18},
                "fix": null,
            })]
        );
    }

    #[test]
    fn json_fix_is_null_for_a_syntax_error_and_its_code_is_null() {
        let items = json_items(&[syntax_error()]);
        assert_eq!(items[0]["code"], Value::Null);
        assert_eq!(items[0]["fix"], Value::Null);
    }

    #[test]
    fn json_fix_object_for_a_safe_fix_with_a_message() {
        let items = json_items(&[rule_finding(Some(fix(
            Applicability::Safe,
            Some("Convert to `match`"),
        )))]);
        assert_eq!(
            items[0]["fix"],
            json!({
                "applicability": "safe",
                "message": "Convert to `match`",
                "edits": [
                    {
                        "content": "match status:\n",
                        "location": {"row": 1, "column": 1},
                        "end_location": {"row": 1, "column": 18},
                    },
                    {
                        "content": "",
                        "location": {"row": 3, "column": 5},
                        "end_location": {"row": 3, "column": 9},
                    },
                ],
            })
        );
    }

    #[test]
    fn json_applicability_is_unsafe_for_an_unsafe_fix() {
        let items = json_items(&[rule_finding(Some(fix(Applicability::Unsafe, None)))]);
        assert_eq!(items[0]["fix"]["applicability"], "unsafe");
    }

    #[test]
    fn json_applicability_is_display_only_for_a_display_only_fix() {
        let items = json_items(&[rule_finding(Some(fix(Applicability::DisplayOnly, None)))]);
        assert_eq!(items[0]["fix"]["applicability"], "display-only");
    }

    #[test]
    fn json_fix_message_is_null_when_there_is_none() {
        let items = json_items(&[rule_finding(Some(fix(Applicability::Safe, None)))]);
        assert_eq!(items[0]["fix"]["message"], Value::Null);
        assert!(
            items[0]["fix"]
                .as_object()
                .is_some_and(|o| o.contains_key("message"))
        );
    }

    #[test]
    fn json_keys_are_written_in_the_documented_order() {
        let raw = json_raw(&[rule_finding(Some(fix(
            Applicability::Safe,
            Some("Convert to `match`"),
        )))]);
        let positions = |keys: &[&str], from: usize| -> Vec<usize> {
            let mut at = from;
            keys.iter()
                .map(|key| {
                    let found = raw[at..]
                        .find(&format!("\"{key}\""))
                        .unwrap_or_else(|| panic!("key {key} after {at} in:\n{raw}"));
                    at += found + key.len();
                    at
                })
                .collect()
        };
        // `positions` panics when a key is missing or out of order.
        let top = positions(
            &[
                "code",
                "message",
                "filename",
                "location",
                "end_location",
                "fix",
                "applicability",
                "message",
                "edits",
                "content",
                "location",
                "end_location",
            ],
            0,
        );
        assert_eq!(top.len(), 12);
    }
}
