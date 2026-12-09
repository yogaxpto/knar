//! `knar check`: discovery, parallel linting and the exit status.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use knar_diagnostics::{Applicability, Diagnostic, Location};
use knar_linter::{DEFAULT_TARGET_VERSION, LinterSettings, PythonVersion, SourceMap, lint_source};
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
    pub fix: Option<FindingFix>,
}

/// The fix of a finding, with locations instead of offsets.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FindingFix {
    pub applicability: Applicability,
    pub message: Option<String>,
    pub edits: Vec<FindingEdit>,
}

/// One text edit of a fix.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FindingEdit {
    pub content: String,
    pub location: Location,
    pub end_location: Location,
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
    let mut files = discovered.files;
    if files.is_empty() && !failed {
        eprintln!("warning: No Python files found");
    }

    // The target version of every file: the flag, else the `requires-python` of the
    // file's directory, resolved once per directory.
    let flag: Option<PythonVersion> = args.target_version.map(Into::into);
    let mut versions: BTreeMap<PathBuf, Option<PythonVersion>> = BTreeMap::new();
    if flag.is_none() {
        let mut failed_dirs = Vec::new();
        for path in &files {
            let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
            if versions.contains_key(&dir) || failed_dirs.contains(&dir) {
                continue;
            }
            match knar_workspace::requires_python(&dir) {
                Ok(version) => {
                    versions.insert(dir, version);
                }
                Err(err) => {
                    eprintln!("error: {err}");
                    failed = true;
                    failed_dirs.push(dir);
                }
            }
        }
        files.retain(|path| {
            let dir = path.parent().unwrap_or(Path::new(""));
            versions.contains_key(dir)
        });
    }

    let results: Vec<Result<Vec<Finding>>> = files
        .par_iter()
        .map(|path| {
            let version = flag
                .or_else(|| {
                    let dir = path.parent().unwrap_or(Path::new(""));
                    versions.get(dir).copied().flatten()
                })
                .unwrap_or(DEFAULT_TARGET_VERSION);
            lint_file(
                path,
                &LinterSettings {
                    target_version: version,
                },
            )
        })
        .collect();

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

fn lint_file(path: &Path, settings: &LinterSettings) -> Result<Vec<Finding>> {
    let display = display_path(path);
    let source =
        fs::read_to_string(path).map_err(|err| anyhow!("Failed to read {display}: {err}"))?;
    let map = SourceMap::new(&source);
    Ok(lint_source(path, &source, settings)
        .into_iter()
        .map(|diagnostic| to_finding(&display, &map, diagnostic))
        .collect())
}

/// Converts a diagnostic of one file into a printable finding.
pub(crate) fn to_finding(path: &str, map: &SourceMap, diagnostic: Diagnostic) -> Finding {
    let fix = diagnostic.fix.as_ref().map(|fix| FindingFix {
        applicability: fix.applicability(),
        message: fix.message().map(str::to_string),
        edits: fix
            .edits()
            .iter()
            .map(|edit| FindingEdit {
                content: edit.content.clone(),
                location: map.location(edit.range.start()),
                end_location: map.location(edit.range.end()),
            })
            .collect(),
    });
    Finding {
        path: path.to_string(),
        start: map.location(diagnostic.range.start()),
        end: map.location(diagnostic.range.end()),
        code: diagnostic.kind.code().map(|code| code.as_str()),
        message: diagnostic.message,
        fix,
    }
}

/// The path as printed: as discovered, without a leading `./`.
fn display_path(path: &Path) -> String {
    let trimmed: PathBuf = path.strip_prefix(".").unwrap_or(path).to_path_buf();
    trimmed.display().to_string()
}

#[cfg(test)]
mod tests {
    use knar_diagnostics::{Applicability, Diagnostic, Edit, Fix, Location, TextRange, TextSize};
    use knar_linter::{Rule, SourceMap};

    use super::{FindingEdit, FindingFix, to_finding};

    /// Multi-byte characters (`é`, `ü`, `€`) come before every range used below.
    const SOURCE: &str = "é = 'ü€'; y = 1\nif y:\n    pass\n";

    fn range_of(needle: &str) -> TextRange {
        let start = SOURCE.find(needle).expect("the needle is in the source");
        TextRange::new(
            TextSize::try_from(start).expect("the offset fits"),
            TextSize::try_from(start + needle.len()).expect("the offset fits"),
        )
    }

    fn at(row: usize, column: usize) -> Location {
        Location { row, column }
    }

    fn diagnostic() -> Diagnostic {
        Diagnostic::rule(
            Rule::IfChainToMatch.code(),
            "Convert `if`/`elif` chain on `y` to `match`",
            range_of("if y:"),
        )
    }

    #[test]
    fn to_finding_copies_the_diagnostic_and_has_no_fix_without_one() {
        let map = SourceMap::new(SOURCE);

        let finding = to_finding("a.py", &map, diagnostic());

        assert_eq!(finding.path, "a.py");
        assert_eq!(finding.start, at(2, 1));
        assert_eq!(finding.end, at(2, 6));
        assert_eq!(finding.code, Some(Rule::IfChainToMatch.code().as_str()));
        assert_eq!(
            finding.message,
            "Convert `if`/`elif` chain on `y` to `match`"
        );
        assert_eq!(finding.fix, None);
    }

    #[test]
    fn to_finding_gives_a_syntax_error_no_code_and_no_fix() {
        let map = SourceMap::new(SOURCE);
        let error = Diagnostic::syntax_error("Expected an expression", range_of("y = 1"));

        let finding = to_finding("a.py", &map, error);

        assert_eq!(finding.code, None);
        // `y` is the 11th character (`é = 'ü€'; ` is 10), though byte 14.
        assert_eq!(finding.start, at(1, 11));
        assert_eq!(finding.fix, None);
    }

    #[test]
    fn to_finding_converts_fix_edits_to_character_columns() {
        let map = SourceMap::new(SOURCE);
        // `'ü€'` is 4 characters but 7 bytes (`ü` 2, `€` 3, two quotes); `é` before it is 2 bytes.
        let fix = Fix::new(
            vec![
                Edit::replacement("x", range_of("'ü€'")),
                Edit::deletion(range_of("pass")),
            ],
            Applicability::Safe,
        )
        .expect("the edits do not overlap")
        .with_message("Convert to `match`");

        let finding = to_finding("a.py", &map, diagnostic().with_fix(fix));

        assert_eq!(
            finding.fix,
            Some(FindingFix {
                applicability: Applicability::Safe,
                message: Some("Convert to `match`".to_string()),
                edits: vec![
                    FindingEdit {
                        content: "x".to_string(),
                        location: at(1, 5),
                        end_location: at(1, 9),
                    },
                    FindingEdit {
                        content: String::new(),
                        location: at(3, 5),
                        end_location: at(3, 9),
                    },
                ],
            })
        );
    }

    #[test]
    fn to_finding_keeps_the_applicability_and_a_missing_message() {
        let map = SourceMap::new(SOURCE);
        let fix = Fix::new(
            vec![Edit::insertion("# note\n", range_of("if y:").start())],
            Applicability::DisplayOnly,
        )
        .expect("one edit cannot overlap");

        let finding = to_finding("a.py", &map, diagnostic().with_fix(fix));

        assert_eq!(
            finding.fix,
            Some(FindingFix {
                applicability: Applicability::DisplayOnly,
                message: None,
                edits: vec![FindingEdit {
                    content: "# note\n".to_string(),
                    location: at(2, 1),
                    end_location: at(2, 1),
                }],
            })
        );
    }
}
