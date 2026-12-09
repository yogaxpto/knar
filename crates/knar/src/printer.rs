//! The report: text and JSON.

use std::io::{self, BufWriter, Write};

use anyhow::{Context, Result};
use knar_diagnostics::{Applicability, Location};
use serde::Serialize;

use crate::args::OutputFormat;
use crate::check::{Finding, FindingEdit, FindingFix};

/// Prints the report to stdout. A closed stdout (`knar check | head`) ends
/// the report quietly.
///
/// `had_errors` is true when a path or file could not be checked: the text
/// report then never claims that all checks passed.
pub fn print(format: OutputFormat, findings: &[Finding], had_errors: bool) -> Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    let written = match format {
        OutputFormat::Text => print_text(&mut out, findings, had_errors),
        OutputFormat::Json => print_json(&mut out, findings),
    }
    .and_then(|()| out.flush());
    match written {
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other.context("Failed to write the report"),
    }
}

fn print_text(out: &mut impl Write, findings: &[Finding], had_errors: bool) -> io::Result<()> {
    if findings.is_empty() {
        if !had_errors {
            writeln!(out, "All checks passed!")?;
        }
        return Ok(());
    }
    for finding in findings {
        let (row, column) = (finding.start.row, finding.start.column);
        match finding.code {
            Some(code) => {
                let marker = match &finding.fix {
                    Some(fix) if fix.applicability == Applicability::Safe => " [*]",
                    _ => "",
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
    let count = findings.len();
    let plural = if count == 1 { "" } else { "s" };
    writeln!(out, "Found {count} error{plural}.")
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

    use super::{print_json, print_text};
    use crate::check::{Finding, FindingEdit, FindingFix};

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
        let mut out = Vec::new();
        print_text(&mut out, findings, false).expect("writing to a Vec succeeds");
        String::from_utf8(out).expect("the report is UTF-8")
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
            "a.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n\
             Found 1 error.\n"
        );
    }

    #[test]
    fn text_does_not_mark_an_unsafe_fix() {
        let report = text(&[rule_finding(Some(fix(Applicability::Unsafe, None)))]);
        assert_eq!(
            report,
            "a.py:1:1: KNR001 Convert `if`/`elif` chain on `status` to `match`\nFound 1 error.\n"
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
            "a.py:1:1: KNR001 [*] Convert `if`/`elif` chain on `status` to `match`\n\
             b.py:3:8: SyntaxError: Expected an expression\n\
             Found 2 errors.\n"
        );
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
