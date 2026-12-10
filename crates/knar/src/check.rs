//! `knar check`: discovery, parallel linting and the exit status.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, anyhow};
use knar_diagnostics::{Applicability, Diagnostic, Location};
use knar_linter::{FixResult, LinterSettings, SourceMap, fix_source, lint_source};
use knar_workspace::{CliOverrides, ProjectConfig, Resolver, discover_with};
use rayon::prelude::*;
use similar::TextDiff;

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
    let resolver = Resolver::new(CliOverrides {
        target_version: args.target_version.map(Into::into),
        select: args.select.clone(),
        ignore: args.ignore.clone(),
        extend_select: args.extend_select.clone(),
    });
    let discovered = match discover_with(&args.paths, &resolver, args.force_exclude) {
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
    if discovered.files.is_empty() && discovered.errors.is_empty() && discovered.excluded.is_empty()
    {
        eprintln!("warning: No Python files found");
    }

    // The settings of every file, resolved once per directory. A config that fails is reported
    // once and the files it governs are dropped.
    let mut configs: HashMap<PathBuf, Option<Arc<ProjectConfig>>> = HashMap::new();
    let mut reported: BTreeSet<String> = BTreeSet::new();
    let mut files: Vec<(PathBuf, LinterSettings)> = Vec::new();
    for path in discovered.files {
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let config = configs
            .entry(dir)
            .or_insert_with_key(|dir| match resolver.resolve(dir) {
                Ok(config) => Some(config),
                Err(err) => {
                    let message = err.to_string();
                    if reported.insert(message.clone()) {
                        eprintln!("error: {message}");
                    }
                    failed = true;
                    None
                }
            });
        if let Some(config) = config {
            let settings = config.settings_for(&path);
            files.push((path, settings));
        }
    }

    let mode = if args.diff {
        Mode::Diff
    } else if args.fix {
        Mode::Fix
    } else {
        Mode::Check
    };
    let results: Vec<Result<FileReport>> = files
        .par_iter()
        .map(|(path, settings)| process_file(path, settings, mode, args.unsafe_fixes))
        .collect();

    let mut findings = Vec::new();
    let mut diffs = Vec::new();
    let mut fixed = 0;
    let mut hidden = 0;
    for result in results {
        match result {
            Ok(report) => {
                findings.extend(report.findings);
                diffs.extend(report.diff);
                fixed += report.fixed;
                hidden += report.hidden;
                for err in report.errors {
                    eprintln!("error: {err}");
                    failed = true;
                }
            }
            Err(err) => {
                eprintln!("error: {err:#}");
                failed = true;
            }
        }
    }
    findings.sort();

    if mode == Mode::Diff {
        diffs.sort();
        let texts: Vec<String> = diffs.into_iter().map(|(_, text)| text).collect();
        printer::print_diffs(&texts)?;
        if let Some(line) = printer::diff_summary(fixed, hidden) {
            eprintln!("{line}");
        }
        return Ok(if failed {
            Status::Error
        } else if texts.is_empty() {
            Status::Clean
        } else {
            Status::Violations
        });
    }

    let summary = printer::Summary {
        fixed,
        unsafe_fixes: args.unsafe_fixes,
        had_errors: failed,
    };
    printer::print(args.output_format, &findings, &summary)?;

    Ok(if failed {
        Status::Error
    } else if findings.is_empty() {
        Status::Clean
    } else {
        Status::Violations
    })
}

/// What `knar check` does with each file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Report only.
    Check,
    /// Apply the fixes and write the changed files.
    Fix,
    /// Print the fixes as a diff and write nothing.
    Diff,
}

/// What one file contributes to the run.
#[derive(Debug, Default)]
struct FileReport {
    findings: Vec<Finding>,
    /// Fixes applied (or, with `--diff`, that would be).
    fixed: usize,
    /// With `--diff`: findings with an unsafe fix the diff does not apply.
    hidden: usize,
    /// With `--diff`: the path and the unified diff of a changed file.
    diff: Option<(String, String)>,
    /// Problems of this file other than a failed read, ready to print after `error: `.
    errors: Vec<String>,
}

fn process_file(
    path: &Path,
    settings: &LinterSettings,
    mode: Mode,
    unsafe_fixes: bool,
) -> Result<FileReport> {
    let display = display_path(path);
    let bytes = fs::read(path).map_err(|err| anyhow!("Failed to read {display}: {err}"))?;
    let source = match String::from_utf8(bytes) {
        Ok(source) => source,
        Err(err) => {
            // Reported like a syntax error; `--fix` and `--diff` leave the file alone.
            return Ok(FileReport {
                findings: vec![not_utf8_finding(&display, &err.utf8_error())],
                ..FileReport::default()
            });
        }
    };
    if mode == Mode::Check {
        let map = SourceMap::new(&source);
        let findings = lint_source(path, &source, settings)
            .into_iter()
            .map(|diagnostic| to_finding(&display, &map, diagnostic))
            .collect();
        return Ok(FileReport {
            findings,
            ..FileReport::default()
        });
    }

    let result = fix_source(path, &source, settings, unsafe_fixes);
    let outcome = fixed_file(&display, &source, result);
    let mut report = FileReport {
        findings: outcome.findings,
        fixed: outcome.fixed,
        hidden: 0,
        diff: None,
        errors: outcome.error.into_iter().collect(),
    };
    if let Some(new) = outcome.write {
        match mode {
            Mode::Diff => {
                report.diff = Some((display.clone(), unified_diff(&display, &source, &new)))
            }
            _ => {
                if let Err(err) = write_atomically(path, &new) {
                    // Nothing was written: the file keeps its findings and none is fixed.
                    let map = SourceMap::new(&source);
                    report.findings = lint_source(path, &source, settings)
                        .into_iter()
                        .map(|diagnostic| to_finding(&display, &map, diagnostic))
                        .collect();
                    report
                        .errors
                        .push(format!("Failed to write {display}: {err}"));
                    report.fixed = 0;
                }
            }
        }
    }
    if mode == Mode::Diff {
        // `--diff` prints no findings; it only counts the unsafe fixes it did not apply.
        report.hidden = printer::hidden_fixes(&report.findings, unsafe_fixes);
        report.findings.clear();
    }
    Ok(report)
}

/// The finding of a file that is not valid UTF-8: shaped like a syntax error at 1:1.
fn not_utf8_finding(path: &str, error: &std::str::Utf8Error) -> Finding {
    let start = Location { row: 1, column: 1 };
    Finding {
        path: path.to_string(),
        start,
        end: start,
        code: None,
        message: format!("file is not valid UTF-8: {error}"),
        fix: None,
    }
}

/// Replaces the file at `path` with `text` all at once: the text goes to a temporary file in the
/// same directory, which takes the permissions of the original and is renamed over it. A symlink
/// stays a link and its target is replaced. On an error the original is unchanged and no
/// temporary file is left behind.
fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    let target = fs::canonicalize(path)?;
    // A file that cannot be written is an error, as with an in-place write. This does not
    // truncate it.
    fs::OpenOptions::new().write(true).open(&target)?;
    let permissions = fs::metadata(&target)?.permissions();
    let dir = target.parent().unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().set_permissions(permissions)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    temp.persist(&target).map_err(|err| err.error)?;
    Ok(())
}

/// The unified diff of one file.
fn unified_diff(path: &str, old: &str, new: &str) -> String {
    let diff = TextDiff::from_lines(old, new);
    format!("{}", diff.unified_diff().header(path, path))
}

/// The outcome of fixing one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FixedFile {
    /// The new text of the file; `None` when there is nothing to write.
    pub write: Option<String>,
    /// What remains, located in the fixed text.
    pub findings: Vec<Finding>,
    /// The fixes applied.
    pub fixed: usize,
    /// Set when the fixes were discarded because they broke the syntax.
    pub error: Option<String>,
}

/// Turns the result of the fix engine into what the binary acts on.
pub(crate) fn fixed_file(display: &str, original: &str, result: FixResult) -> FixedFile {
    let findings = {
        let map = SourceMap::new(&result.source);
        result
            .diagnostics
            .into_iter()
            .map(|diagnostic| to_finding(display, &map, diagnostic))
            .collect()
    };
    let error = result.introduced_syntax_error.map(|detail| {
        format!("Fix introduced a syntax error in {display}, its changes were discarded: {detail}")
    });
    let write = (error.is_none() && result.source != original).then_some(result.source);
    FixedFile {
        write,
        findings,
        fixed: result.fixed,
        error,
    }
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
    use knar_linter::{FixResult, Rule, SourceMap};

    use super::{FindingEdit, FindingFix, fixed_file, to_finding};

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

    // The result of `--fix` for one file

    /// A syntax error of the file, at `x = = 1`.
    const BROKEN: &str = "x = = 1\n";
    const CHAIN: &str = "if s == 1:\n    pass\nelif s == 2:\n    pass\nelif s == 3:\n    pass\n";
    const FIXED_CHAIN: &str = "match s:\n    case 1:\n        pass\n    case 2:\n        pass\n    case 3:\n        pass\n";

    fn range_in(source: &str, needle: &str) -> TextRange {
        let start = source.find(needle).expect("the needle is in the source");
        TextRange::new(
            TextSize::try_from(start).expect("the offset fits"),
            TextSize::try_from(start + needle.len()).expect("the offset fits"),
        )
    }

    #[test]
    fn a_fix_that_broke_the_syntax_is_reported_and_nothing_is_written() {
        let result = FixResult {
            source: CHAIN.to_string(),
            diagnostics: Vec::new(),
            fixed: 0,
            introduced_syntax_error: Some("Expected an expression at 3:8".to_string()),
        };

        let outcome = fixed_file("a.py", CHAIN, result);

        assert_eq!(
            outcome.error.as_deref(),
            Some(
                "Fix introduced a syntax error in a.py, its changes were discarded: \
                 Expected an expression at 3:8"
            )
        );
        assert_eq!(outcome.write, None);
        assert_eq!(outcome.fixed, 0);
    }

    #[test]
    fn a_discarded_fix_reports_the_findings_of_the_original_source() {
        let diagnostic = Diagnostic::rule(
            Rule::IfChainToMatch.code(),
            "Convert `if`/`elif` chain on `s` to `match`",
            range_in(CHAIN, "if s == 1:"),
        );
        let result = FixResult {
            source: CHAIN.to_string(),
            diagnostics: vec![diagnostic],
            fixed: 0,
            introduced_syntax_error: Some("Expected an expression at 3:8".to_string()),
        };

        let outcome = fixed_file("sub/a.py", CHAIN, result);

        assert_eq!(outcome.write, None);
        assert_eq!(outcome.findings.len(), 1);
        assert_eq!(outcome.findings[0].path, "sub/a.py");
        assert_eq!(outcome.findings[0].start, at(1, 1));
        assert_eq!(outcome.findings[0].end, at(1, 11));
    }

    #[test]
    fn a_changed_source_is_written_and_the_fixes_are_counted() {
        let result = FixResult {
            source: FIXED_CHAIN.to_string(),
            diagnostics: Vec::new(),
            fixed: 1,
            introduced_syntax_error: None,
        };

        let outcome = fixed_file("a.py", CHAIN, result);

        assert_eq!(outcome.write.as_deref(), Some(FIXED_CHAIN));
        assert_eq!(outcome.fixed, 1);
        assert_eq!(outcome.error, None);
        assert_eq!(outcome.findings, Vec::new());
    }

    #[test]
    fn the_remaining_findings_are_located_in_the_fixed_source() {
        // `x` was moved down by the fix: its error is on line 8 of the new text.
        let fixed_source = format!("{FIXED_CHAIN}{BROKEN}");
        let diagnostic =
            Diagnostic::syntax_error("Expected an expression", range_in(&fixed_source, "= 1"));
        let result = FixResult {
            source: fixed_source.clone(),
            diagnostics: vec![diagnostic],
            fixed: 1,
            introduced_syntax_error: None,
        };

        let outcome = fixed_file("a.py", &format!("{CHAIN}{BROKEN}"), result);

        assert_eq!(outcome.write, Some(fixed_source));
        assert_eq!(outcome.findings.len(), 1);
        assert_eq!(outcome.findings[0].start, at(8, 5));
    }

    #[test]
    fn an_unchanged_source_is_not_written() {
        let result = FixResult {
            source: CHAIN.to_string(),
            diagnostics: Vec::new(),
            fixed: 0,
            introduced_syntax_error: None,
        };

        let outcome = fixed_file("a.py", CHAIN, result);

        assert_eq!(outcome.write, None);
        assert_eq!(outcome.fixed, 0);
        assert_eq!(outcome.error, None);
    }
}
