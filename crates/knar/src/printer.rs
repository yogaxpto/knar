//! The report: text and JSON.

use std::io::{self, BufWriter, Write};

use anyhow::{Context, Result};
use knar_diagnostics::Location;
use serde::Serialize;

use crate::args::OutputFormat;
use crate::check::Finding;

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
        writeln!(
            out,
            "{}:{}:{}: {}: {}",
            finding.path,
            finding.start.row,
            finding.start.column,
            finding.code.unwrap_or("SyntaxError"),
            finding.message
        )?;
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
    fix: Option<()>,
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
            fix: None,
        })
        .collect();
    serde_json::to_writer_pretty(&mut *out, &items)?;
    writeln!(out)
}
