//! `knar check`: discovery, parallel linting and the exit status.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use knar_diagnostics::Location;
use knar_linter::{SourceMap, lint_source};
use rayon::prelude::*;

use crate::args::CheckArgs;
use crate::printer;

/// One diagnostic of one file, ready to print.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub path: String,
    pub start: Location,
    pub end: Location,
    pub code: Option<&'static str>,
    pub message: String,
}

/// How the run ended: the process exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Clean,
    Violations,
    Error,
}

impl From<Status> for std::process::ExitCode {
    fn from(status: Status) -> Self {
        match status {
            Status::Clean => Self::from(0),
            Status::Violations => Self::from(1),
            Status::Error => Self::from(2),
        }
    }
}

pub fn check(args: &CheckArgs) -> Result<Status> {
    let discovered = match knar_workspace::discover(&args.paths) {
        Ok(discovered) => discovered,
        Err(err) => {
            eprintln!("error: {err}");
            return Ok(Status::Error);
        }
    };
    let mut failed = false;
    for err in &discovered.errors {
        eprintln!("error: {err}");
        failed = true;
    }
    let files = discovered.files;
    if files.is_empty() && !failed {
        eprintln!("warning: No Python files found");
    }

    let results: Vec<Result<Vec<Finding>>> = files.par_iter().map(|path| lint_file(path)).collect();

    let mut findings = Vec::new();
    for result in results {
        match result {
            Ok(file_findings) => findings.extend(file_findings),
            Err(err) => {
                eprintln!("error: {err:#}");
                failed = true;
            }
        }
    }
    findings.sort();

    printer::print(args.output_format, &findings, failed)?;

    Ok(if failed {
        Status::Error
    } else if findings.is_empty() {
        Status::Clean
    } else {
        Status::Violations
    })
}

fn lint_file(path: &Path) -> Result<Vec<Finding>> {
    let display = display_path(path);
    let source =
        fs::read_to_string(path).map_err(|err| anyhow!("Failed to read {display}: {err}"))?;
    let map = SourceMap::new(&source);
    Ok(lint_source(path, &source)
        .into_iter()
        .map(|diagnostic| Finding {
            path: display.clone(),
            start: map.location(diagnostic.range.start()),
            end: map.location(diagnostic.range.end()),
            code: diagnostic.kind.code().map(|code| code.as_str()),
            message: diagnostic.message,
        })
        .collect())
}

/// The path as printed: as discovered, without a leading `./`.
fn display_path(path: &Path) -> String {
    let trimmed: PathBuf = path.strip_prefix(".").unwrap_or(path).to_path_buf();
    trimmed.display().to_string()
}
