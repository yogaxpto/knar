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

#[cfg(test)]
mod tests {
    use super::*;

    use knar_diagnostics::TextRange;
    use knar_python::ast::PySourceType;

    use crate::Rule;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::from(start), TextSize::from(end))
    }

    fn edit(start: u32, end: u32, content: &str) -> Edit {
        Edit::replacement(content, range(start, end))
    }

    fn fix_of(edits: Vec<Edit>, applicability: Applicability) -> Fix {
        Fix::new(edits, applicability).expect("the test edits do not overlap")
    }

    /// A diagnostic of the rule code of KNR001 that carries a one-edit fix.
    fn fixable(
        message: &str,
        start: u32,
        end: u32,
        content: &str,
        applicability: Applicability,
    ) -> Diagnostic {
        Diagnostic::rule(Rule::IfChainToMatch.code(), message, range(start, end))
            .with_fix(fix_of(vec![edit(start, end, content)], applicability))
    }

    /// A diagnostic without a fix.
    fn unfixable(message: &str, start: u32, end: u32) -> Diagnostic {
        Diagnostic::rule(Rule::IfChainToMatch.code(), message, range(start, end))
    }

    /// One fixable diagnostic per occurrence of `old` in `text`, each replacing it with `new`.
    fn replace_every(
        text: &str,
        old: &str,
        new: &str,
        applicability: Applicability,
    ) -> Vec<Diagnostic> {
        text.match_indices(old)
            .map(|(start, found)| {
                let start = u32::try_from(start).expect("small test source");
                let end = start + u32::try_from(found.len()).expect("small test source");
                fixable("replace", start, end, new, applicability)
            })
            .collect()
    }

    fn path() -> &'static Path {
        Path::new("a.py")
    }

    /// The first parse error of `text` as the engine reports it: "{message} at {row}:{column}".
    fn first_parse_error(text: &str) -> String {
        let parsed = parse_unchecked_source(text, PySourceType::Python);
        let error = parsed
            .errors()
            .first()
            .expect("the test text must not parse");
        let location = SourceMap::new(text).location(error.location.start());
        format!("{} at {}:{}", error.error, location.row, location.column)
    }

    // Applying fixes

    #[test]
    fn a_safe_fix_is_applied_and_counted() {
        let mut calls = 0;
        let result = fix_with(path(), "x = foo\n", false, |text| {
            calls += 1;
            replace_every(text, "foo", "bar", Applicability::Safe)
        });

        assert_eq!(result.source, "x = bar\n");
        assert_eq!(result.fixed, 1);
        assert_eq!(result.introduced_syntax_error, None);
        assert!(result.diagnostics.is_empty());
        assert_eq!(calls, 2);
    }

    #[test]
    fn the_linter_runs_again_on_the_fixed_text_until_no_fix_applies() {
        let mut seen = Vec::new();
        let result = fix_with(path(), "one = 1\n", false, |text| {
            seen.push(text.to_owned());
            let mut diagnostics = replace_every(text, "one", "two", Applicability::Safe);
            diagnostics.extend(replace_every(text, "two", "three", Applicability::Safe));
            diagnostics
        });

        assert_eq!(seen, ["one = 1\n", "two = 1\n", "three = 1\n"]);
        assert_eq!(result.source, "three = 1\n");
        assert_eq!(result.fixed, 2);
        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn the_remaining_diagnostics_are_those_of_the_final_text() {
        let lint = |text: &str| {
            let mut diagnostics = replace_every(text, "foo", "bar", Applicability::Safe);
            diagnostics.extend(
                text.match_indices("bar")
                    .map(|(start, _)| unfixable("bar is left", start as u32, start as u32 + 3)),
            );
            diagnostics
        };

        let result = fix_with(path(), "x = foo\n", false, lint);

        assert_eq!(result.source, "x = bar\n");
        assert_eq!(result.fixed, 1);
        assert_eq!(result.diagnostics, [unfixable("bar is left", 4, 7)]);
    }

    #[test]
    fn an_unsafe_fix_is_applied_only_with_unsafe_fixes() {
        let lint = |text: &str| replace_every(text, "foo", "bar", Applicability::Unsafe);

        let without = fix_with(path(), "x = foo\n", false, lint);
        assert_eq!(without.source, "x = foo\n");
        assert_eq!(without.fixed, 0);
        assert_eq!(without.diagnostics, lint("x = foo\n"));

        let with = fix_with(path(), "x = foo\n", true, lint);
        assert_eq!(with.source, "x = bar\n");
        assert_eq!(with.fixed, 1);
        assert!(with.diagnostics.is_empty());
    }

    #[test]
    fn a_safe_fix_is_applied_with_unsafe_fixes_too() {
        let result = fix_with(path(), "x = foo\n", true, |text| {
            replace_every(text, "foo", "bar", Applicability::Safe)
        });

        assert_eq!(result.source, "x = bar\n");
        assert_eq!(result.fixed, 1);
    }

    #[test]
    fn a_display_only_fix_is_never_applied() {
        let lint = |text: &str| replace_every(text, "foo", "bar", Applicability::DisplayOnly);

        for unsafe_fixes in [false, true] {
            let result = fix_with(path(), "x = foo\n", unsafe_fixes, lint);

            assert_eq!(result.source, "x = foo\n", "unsafe_fixes = {unsafe_fixes}");
            assert_eq!(result.fixed, 0, "unsafe_fixes = {unsafe_fixes}");
            assert_eq!(result.diagnostics, lint("x = foo\n"));
            assert_eq!(result.introduced_syntax_error, None);
        }
    }

    #[test]
    fn a_diagnostic_without_a_fix_changes_nothing() {
        let result = fix_with(path(), "x = 1\n", true, |_| vec![unfixable("no fix", 0, 1)]);

        assert_eq!(result.source, "x = 1\n");
        assert_eq!(result.fixed, 0);
        assert_eq!(result.diagnostics, [unfixable("no fix", 0, 1)]);
    }

    #[test]
    fn two_fixes_that_do_not_overlap_apply_in_one_round() {
        let mut calls = 0;
        let result = fix_with(path(), "a = b\nc = b\n", false, |text| {
            calls += 1;
            replace_every(text, "b", "z", Applicability::Safe)
        });

        assert_eq!(result.source, "a = z\nc = z\n");
        assert_eq!(result.fixed, 2);
        assert_eq!(calls, 2, "one round of fixes, then the final lint");
    }

    #[test]
    fn of_two_overlapping_fixes_the_one_starting_first_applies_and_the_other_waits() {
        let mut seen = Vec::new();
        let result = fix_with(path(), "abc = 1\n", false, |text| {
            seen.push(text.to_owned());
            match text {
                // Listed out of order: the engine sorts by the start of the first edit.
                "abc = 1\n" => vec![
                    fixable("second", 1, 3, "yz", Applicability::Safe),
                    fixable("first", 0, 2, "xy", Applicability::Safe),
                ],
                // The waiting fix is computed again on the text of round 1.
                "xyc = 1\n" => vec![fixable("second again", 2, 3, "z", Applicability::Safe)],
                _ => Vec::new(),
            }
        });

        assert_eq!(seen, ["abc = 1\n", "xyc = 1\n", "xyz = 1\n"]);
        assert_eq!(result.source, "xyz = 1\n");
        assert_eq!(result.fixed, 2);
    }

    #[test]
    fn of_two_fixes_starting_at_the_same_offset_the_first_diagnostic_applies() {
        let mut seen = Vec::new();
        let result = fix_with(path(), "a = 1\n", false, |text| {
            seen.push(text.to_owned());
            match text {
                "a = 1\n" => vec![
                    fixable("first", 0, 1, "x", Applicability::Safe),
                    fixable("second", 0, 1, "y", Applicability::Safe),
                ],
                _ => Vec::new(),
            }
        });

        assert_eq!(seen, ["a = 1\n", "x = 1\n"]);
        assert_eq!(result.source, "x = 1\n");
        assert_eq!(result.fixed, 1);
    }

    #[test]
    fn an_empty_edit_at_the_end_of_an_applied_edit_waits_for_the_next_round() {
        let mut seen = Vec::new();
        let result = fix_with(path(), "a = 1\n", false, |text| {
            seen.push(text.to_owned());
            let insertion = |content: &str| {
                Diagnostic::rule(Rule::IfChainToMatch.code(), "insert", range(1, 1)).with_fix(
                    fix_of(
                        vec![Edit::insertion(content, TextSize::from(1))],
                        Applicability::Safe,
                    ),
                )
            };
            match text {
                "a = 1\n" => vec![
                    insertion("y"),
                    fixable("replace", 0, 1, "x", Applicability::Safe),
                ],
                "x = 1\n" => vec![insertion("y")],
                _ => Vec::new(),
            }
        });

        assert_eq!(seen, ["a = 1\n", "x = 1\n", "xy = 1\n"]);
        assert_eq!(result.source, "xy = 1\n");
        assert_eq!(result.fixed, 2);
    }

    #[test]
    fn a_fix_with_several_edits_applies_all_of_them_and_counts_once() {
        let result = fix_with(path(), "a = b\n", false, |text| match text {
            "a = b\n" => vec![
                Diagnostic::rule(Rule::IfChainToMatch.code(), "swap", range(0, 5)).with_fix(
                    fix_of(vec![edit(0, 1, "x"), edit(4, 5, "y")], Applicability::Safe),
                ),
            ],
            _ => Vec::new(),
        });

        assert_eq!(result.source, "x = y\n");
        assert_eq!(result.fixed, 1);
    }

    // The loop cap

    /// Bumps the number after `n = `: every text has exactly one fix.
    fn count_up(text: &str) -> Vec<Diagnostic> {
        let number: u32 = text
            .trim_end()
            .strip_prefix("n = ")
            .and_then(|digits| digits.parse().ok())
            .expect("the text is `n = <number>`");
        let end = 4 + u32::try_from(number.to_string().len()).expect("small number");
        vec![fixable(
            "count",
            4,
            end,
            &(number + 1).to_string(),
            Applicability::Safe,
        )]
    }

    #[test]
    fn the_loop_stops_after_the_maximum_number_of_rounds() {
        assert_eq!(MAX_FIX_ITERATIONS, 10);

        let mut calls = 0;
        let result = fix_with(path(), "n = 0\n", false, |text| {
            calls += 1;
            count_up(text)
        });

        assert_eq!(result.source, "n = 10\n");
        assert_eq!(result.fixed, 10);
        assert_eq!(calls, 11, "ten rounds, then the final lint");
        assert_eq!(result.introduced_syntax_error, None);
    }

    #[test]
    fn the_diagnostics_after_the_cap_are_those_of_the_text_that_was_not_fixed_further() {
        let result = fix_with(path(), "n = 0\n", false, count_up);

        assert_eq!(result.diagnostics, count_up("n = 10\n"));
    }

    // The re-parse guard

    #[test]
    fn a_safe_fix_whose_output_does_not_parse_is_discarded() {
        let lint = |text: &str| replace_every(text, "pass", "pass(", Applicability::Safe);

        let result = fix_with(path(), "pass\n", false, lint);

        assert_eq!(result.source, "pass\n");
        assert_eq!(result.fixed, 0);
        assert_eq!(result.diagnostics, lint("pass\n"));
        let detail = result
            .introduced_syntax_error
            .expect("the guard reports the parse error");
        assert_eq!(detail, first_parse_error("pass(\n"));
        assert!(detail.contains(" at "), "detail: {detail}");
    }

    #[test]
    fn the_guard_error_ends_with_the_row_and_column_of_the_bad_output() {
        let lint = |text: &str| replace_every(text, "pass", "x = (", Applicability::Safe);

        let result = fix_with(path(), "if True:\n    pass\n", false, lint);

        let detail = result
            .introduced_syntax_error
            .expect("the guard reports the parse error");
        let bad = "if True:\n    x = (\n";
        let parsed = parse_unchecked_source(bad, PySourceType::Python);
        let location = SourceMap::new(bad).location(parsed.errors()[0].location.start());
        assert!(
            detail.ends_with(&format!(" at {}:{}", location.row, location.column)),
            "detail: {detail}"
        );
    }

    #[test]
    fn a_guard_in_round_two_discards_the_fixes_of_round_one() {
        let lint = |text: &str| match text {
            "a = 1\n" => vec![fixable("first", 4, 5, "2", Applicability::Safe)],
            "a = 2\n" => vec![fixable("second", 0, 1, "(", Applicability::Safe)],
            _ => Vec::new(),
        };

        let result = fix_with(path(), "a = 1\n", false, lint);

        assert_eq!(result.source, "a = 1\n");
        assert_eq!(result.fixed, 0);
        assert_eq!(result.diagnostics, lint("a = 1\n"));
        assert_eq!(
            result.introduced_syntax_error,
            Some(first_parse_error("( = 2\n"))
        );
    }

    #[test]
    fn an_input_with_a_syntax_error_is_never_fixed() {
        let diagnostics = vec![
            Diagnostic::syntax_error("Expected an expression", range(4, 5)),
            fixable("replace", 0, 1, "x", Applicability::Safe),
        ];

        let result = fix_with(path(), "a = )\n", true, |_| diagnostics.clone());

        assert_eq!(result.source, "a = )\n");
        assert_eq!(result.fixed, 0);
        assert_eq!(result.diagnostics, diagnostics);
        assert_eq!(result.introduced_syntax_error, None);
    }

    #[test]
    fn the_introduced_syntax_error_is_none_when_the_fixes_succeed() {
        let result = fix_with(path(), "x = foo\n", false, |text| {
            replace_every(text, "foo", "bar", Applicability::Safe)
        });

        assert_eq!(result.introduced_syntax_error, None);
    }

    // fix_source

    #[test]
    fn fix_source_with_nothing_fixable_returns_the_input() {
        let result = fix_source(path(), "x = 1\n", &LinterSettings::default(), false);

        assert_eq!(
            result,
            FixResult {
                source: "x = 1\n".to_owned(),
                diagnostics: Vec::new(),
                fixed: 0,
                introduced_syntax_error: None,
            }
        );
    }

    #[test]
    fn fix_source_leaves_a_file_with_a_syntax_error_alone() {
        let source = "def (:\n";

        let result = fix_source(path(), source, &LinterSettings::default(), true);

        assert_eq!(result.source, source);
        assert_eq!(result.fixed, 0);
        assert!(!result.diagnostics.is_empty());
        assert_eq!(result.introduced_syntax_error, None);
    }
}
