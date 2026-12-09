//! The fix engine: applies the edits of fixes, loops until stable and re-parses every round.

use std::path::Path;

use knar_diagnostics::{Applicability, Diagnostic, DiagnosticKind, Edit, Fix, TextSize};
use knar_python::parser::parse_unchecked_source;

use crate::{LinterSettings, SourceMap, lint_source, source_type_of};

/// The most rounds of fixing one file gets; a fix that is still pending after them is left.
pub const MAX_FIX_ITERATIONS: usize = 10;

/// What [`fix_source`] and [`fix_with`] return for one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixResult {
    /// The fixed source; the input unchanged when nothing applied or the guard fired.
    pub source: String,
    /// The diagnostics of `source`, sorted as `lint_source` sorts them: what remains.
    pub diagnostics: Vec<Diagnostic>,
    /// Fixes applied over all rounds; 0 when the guard fired.
    pub fixed: usize,
    /// Set when a round's output did not parse: every fix of the file is discarded
    /// (`source` is the input, `diagnostics` those of the input, `fixed` 0).
    /// The text is the first parse error of the bad output: "{message} at {row}:{column}".
    pub introduced_syntax_error: Option<String>,
}

/// Lints `source` with `lint_source` and applies its fixes until stable.
///
/// `Safe` fixes are always applied, `Unsafe` ones only with `unsafe_fixes`, `DisplayOnly`
/// ones never. A source that does not parse is never fixed.
pub fn fix_source(
    path: &Path,
    source: &str,
    settings: &LinterSettings,
    unsafe_fixes: bool,
) -> FixResult {
    fix_with(path, source, unsafe_fixes, |text| {
        lint_source(path, text, settings)
    })
}

/// The loop behind [`fix_source`], with the linter passed in. `path` picks the parse mode
/// (`.pyi` is a stub).
///
/// Each round lints the current text and applies the applicable fixes that do not overlap,
/// the one starting first winning; the others wait for the next round. The output of each
/// round is parsed again: when it does not parse, every fix of the file is discarded and the
/// error is reported in `introduced_syntax_error`. After [`MAX_FIX_ITERATIONS`] rounds the
/// text is linted once more and left as it is.
pub fn fix_with(
    path: &Path,
    source: &str,
    unsafe_fixes: bool,
    mut lint: impl FnMut(&str) -> Vec<Diagnostic>,
) -> FixResult {
    let mut current = source.to_owned();
    let mut fixed = 0;
    let mut original: Vec<Diagnostic> = Vec::new();

    for round in 1..=MAX_FIX_ITERATIONS {
        let diagnostics = lint(&current);
        if round == 1
            && diagnostics
                .iter()
                .any(|diagnostic| diagnostic.kind == DiagnosticKind::SyntaxError)
        {
            return FixResult {
                source: current,
                diagnostics,
                fixed: 0,
                introduced_syntax_error: None,
            };
        }

        let Some((next, applied)) = apply_round(&current, &diagnostics, unsafe_fixes) else {
            return FixResult {
                source: current,
                diagnostics,
                fixed,
                introduced_syntax_error: None,
            };
        };

        if round == 1 {
            original = diagnostics;
        }
        if let Some(detail) = first_parse_error(path, &next) {
            return FixResult {
                source: source.to_owned(),
                diagnostics: original,
                fixed: 0,
                introduced_syntax_error: Some(detail),
            };
        }
        fixed += applied;
        current = next;
    }

    let diagnostics = lint(&current);
    FixResult {
        source: current,
        diagnostics,
        fixed,
        introduced_syntax_error: None,
    }
}

/// Applies one round of fixes to `source`: the new text and the number of fixes applied, or
/// `None` when no fix applied.
fn apply_round(
    source: &str,
    diagnostics: &[Diagnostic],
    unsafe_fixes: bool,
) -> Option<(String, usize)> {
    let mut candidates: Vec<&Fix> = diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.fix.as_ref())
        .filter(|fix| is_applicable(fix, source, unsafe_fixes))
        .collect();
    // Stable: fixes starting at the same offset keep the order of their diagnostics.
    candidates.sort_by_key(|fix| fix.edits().first().map(|edit| edit.range.start()));

    let mut furthest_end: Option<TextSize> = None;
    let mut edits: Vec<&Edit> = Vec::new();
    let mut applied = 0;
    for fix in candidates {
        let waits = fix.edits().iter().any(|edit| {
            furthest_end.is_some_and(|end| {
                edit.range.start() < end || (edit.range.is_empty() && edit.range.start() == end)
            })
        });
        if waits {
            continue;
        }
        if let Some(end) = fix.edits().iter().map(|edit| edit.range.end()).max() {
            furthest_end = furthest_end.max(Some(end));
        }
        edits.extend(fix.edits());
        applied += 1;
    }
    if applied == 0 {
        return None;
    }

    edits.sort_by_key(|edit| (edit.range.start(), edit.range.end()));
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    for edit in edits {
        let (start, end) = (
            usize::from(edit.range.start()),
            usize::from(edit.range.end()),
        );
        output.push_str(source.get(cursor..start)?);
        output.push_str(&edit.content);
        cursor = end;
    }
    output.push_str(source.get(cursor..)?);
    Some((output, applied))
}

/// Whether the engine may apply `fix` to `source`: its applicability is allowed, it has
/// edits, and every edit lies inside the source on character boundaries.
fn is_applicable(fix: &Fix, source: &str, unsafe_fixes: bool) -> bool {
    let allowed = match fix.applicability() {
        Applicability::Safe => true,
        Applicability::Unsafe => unsafe_fixes,
        Applicability::DisplayOnly => false,
    };
    allowed
        && !fix.edits().is_empty()
        && fix.edits().iter().all(|edit| {
            let (start, end) = (
                usize::from(edit.range.start()),
                usize::from(edit.range.end()),
            );
            end <= source.len() && source.is_char_boundary(start) && source.is_char_boundary(end)
        })
}

/// The first parse error of `text` as "{message} at {row}:{column}", or `None` when it parses.
fn first_parse_error(path: &Path, text: &str) -> Option<String> {
    let parsed = parse_unchecked_source(text, source_type_of(path));
    let error = parsed.errors().first()?;
    let location = SourceMap::new(text).location(error.location.start());
    Some(format!(
        "{} at {}:{}",
        error.error, location.row, location.column
    ))
}
