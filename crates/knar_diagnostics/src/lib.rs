//! Diagnostics, fixes and edits: what a rule reports and how its fix is applied.

use std::fmt;

pub use knar_python::text_size::{TextRange, TextSize};

/// How far a fix can be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Applicability {
    Safe,
    Unsafe,
    DisplayOnly,
}

/// One text edit: the range it replaces and what goes there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub range: TextRange,
    pub content: String,
}

impl Edit {
    /// Replaces `range` with `content`.
    pub fn replacement(content: impl Into<String>, range: TextRange) -> Self {
        Self {
            range,
            content: content.into(),
        }
    }

    /// Deletes `range`.
    pub fn deletion(range: TextRange) -> Self {
        Self::replacement("", range)
    }

    /// Inserts `content` at `at`.
    pub fn insertion(content: impl Into<String>, at: TextSize) -> Self {
        Self::replacement(content, TextRange::empty(at))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("fix edits overlap")]
pub struct OverlappingEdits;

/// A set of non-overlapping edits that together form one fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    edits: Vec<Edit>,
    applicability: Applicability,
    message: Option<String>,
}

impl Fix {
    /// Sorts edits by start; Err if any two edits overlap (touching ends are fine; two
    /// insertions at the same offset overlap).
    pub fn new(
        mut edits: Vec<Edit>,
        applicability: Applicability,
    ) -> Result<Fix, OverlappingEdits> {
        edits.sort_by_key(|edit| (edit.range.start(), edit.range.end()));
        let overlaps = edits.windows(2).any(|pair| {
            let (first, second) = (pair[0].range, pair[1].range);
            first.end() > second.start() || (first.is_empty() && first == second)
        });
        if overlaps {
            return Err(OverlappingEdits);
        }
        Ok(Fix {
            edits,
            applicability,
            message: None,
        })
    }

    /// Sets the fix's title, shown as the json `fix.message`.
    #[must_use]
    pub fn with_message(self, message: impl Into<String>) -> Self {
        Self {
            message: Some(message.into()),
            ..self
        }
    }

    /// The fix's title; `None` unless [`Fix::with_message`] was called.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// The edits, sorted by range start.
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    /// How far this fix can be trusted.
    pub fn applicability(&self) -> Applicability {
        self.applicability
    }
}

/// The code of a rule, built only from rule metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuleCode(&'static str);

impl RuleCode {
    pub const fn new(code: &'static str) -> Self {
        Self(code)
    }

    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

impl fmt::Display for RuleCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiagnosticKind {
    SyntaxError,
    Rule(RuleCode),
}

impl DiagnosticKind {
    /// The rule code, or `None` for a syntax error.
    pub fn code(&self) -> Option<RuleCode> {
        match self {
            Self::SyntaxError => None,
            Self::Rule(code) => Some(*code),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub range: TextRange,
    pub message: String,
    pub fix: Option<Fix>,
}

impl Diagnostic {
    /// A syntax error without a fix.
    pub fn syntax_error(message: impl Into<String>, range: TextRange) -> Self {
        Self {
            kind: DiagnosticKind::SyntaxError,
            range,
            message: message.into(),
            fix: None,
        }
    }

    /// A rule violation without a fix.
    pub fn rule(code: RuleCode, message: impl Into<String>, range: TextRange) -> Self {
        Self {
            kind: DiagnosticKind::Rule(code),
            range,
            message: message.into(),
            fix: None,
        }
    }

    /// Attaches `fix`.
    pub fn with_fix(self, fix: Fix) -> Self {
        Self {
            fix: Some(fix),
            ..self
        }
    }
}

/// 1-based row and column; column counts characters (not bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Location {
    pub row: usize,
    pub column: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::from(start), TextSize::from(end))
    }

    fn at(offset: u32) -> TextSize {
        TextSize::from(offset)
    }

    fn starts(fix: &Fix) -> Vec<u32> {
        fix.edits().iter().map(|e| e.range.start().into()).collect()
    }

    // Edit

    #[test]
    fn replacement_keeps_range_and_content() {
        let edit = Edit::replacement("new", range(2, 5));
        assert_eq!(edit.range, range(2, 5));
        assert_eq!(edit.content, "new");
    }

    #[test]
    fn replacement_accepts_an_owned_string() {
        let edit = Edit::replacement(String::from("owned"), range(0, 1));
        assert_eq!(edit.content, "owned");
    }

    #[test]
    fn deletion_has_empty_content_and_the_given_range() {
        let edit = Edit::deletion(range(3, 9));
        assert_eq!(edit.range, range(3, 9));
        assert_eq!(edit.content, "");
    }

    #[test]
    fn insertion_is_an_empty_range_at_the_offset() {
        let edit = Edit::insertion("text", at(4));
        assert_eq!(edit.range, TextRange::empty(at(4)));
        assert!(edit.range.is_empty());
        assert_eq!(edit.content, "text");
    }

    // Fix

    #[test]
    fn fix_sorts_edits_by_start() {
        let fix = Fix::new(
            vec![
                Edit::deletion(range(10, 12)),
                Edit::replacement("a", range(0, 3)),
                Edit::insertion("b", at(5)),
            ],
            Applicability::Safe,
        )
        .expect("disjoint edits are accepted");
        assert_eq!(starts(&fix), vec![0, 5, 10]);
        assert_eq!(fix.edits()[0].content, "a");
        assert_eq!(fix.edits()[1].content, "b");
        assert_eq!(fix.edits()[2].content, "");
    }

    #[test]
    fn fix_keeps_the_applicability_it_was_given() {
        for applicability in [
            Applicability::Safe,
            Applicability::Unsafe,
            Applicability::DisplayOnly,
        ] {
            let fix = Fix::new(vec![Edit::deletion(range(0, 1))], applicability)
                .expect("a single edit is accepted");
            assert_eq!(fix.applicability(), applicability);
        }
    }

    #[test]
    fn fix_accepts_no_edits() {
        let fix = Fix::new(vec![], Applicability::Safe).expect("an empty fix is accepted");
        assert!(fix.edits().is_empty());
    }

    #[test]
    fn fix_rejects_overlapping_ranges() {
        let result = Fix::new(
            vec![Edit::deletion(range(0, 5)), Edit::deletion(range(3, 8))],
            Applicability::Safe,
        );
        assert_eq!(result, Err(OverlappingEdits));
    }

    #[test]
    fn fix_rejects_overlapping_ranges_given_out_of_order() {
        let result = Fix::new(
            vec![Edit::deletion(range(3, 8)), Edit::deletion(range(0, 5))],
            Applicability::Safe,
        );
        assert_eq!(result, Err(OverlappingEdits));
    }

    #[test]
    fn fix_rejects_an_edit_contained_in_another() {
        let result = Fix::new(
            vec![Edit::deletion(range(0, 10)), Edit::deletion(range(2, 4))],
            Applicability::Unsafe,
        );
        assert_eq!(result, Err(OverlappingEdits));
    }

    #[test]
    fn fix_rejects_two_insertions_at_the_same_offset() {
        let result = Fix::new(
            vec![Edit::insertion("a", at(4)), Edit::insertion("b", at(4))],
            Applicability::Safe,
        );
        assert_eq!(result, Err(OverlappingEdits));
    }

    #[test]
    fn fix_rejects_an_insertion_inside_a_replaced_range() {
        let result = Fix::new(
            vec![
                Edit::replacement("x", range(0, 5)),
                Edit::insertion("y", at(3)),
            ],
            Applicability::Safe,
        );
        assert_eq!(result, Err(OverlappingEdits));
    }

    #[test]
    fn fix_accepts_edits_that_touch() {
        let fix = Fix::new(
            vec![Edit::deletion(range(3, 6)), Edit::deletion(range(0, 3))],
            Applicability::Safe,
        )
        .expect("touching edits do not overlap");
        assert_eq!(starts(&fix), vec![0, 3]);
    }

    #[test]
    fn fix_accepts_an_insertion_at_the_end_of_an_edit() {
        let fix = Fix::new(
            vec![Edit::insertion("y", at(3)), Edit::deletion(range(0, 3))],
            Applicability::Safe,
        )
        .expect("an insertion at the end of a range does not overlap it");
        assert_eq!(starts(&fix), vec![0, 3]);
    }

    #[test]
    fn fix_accepts_insertions_at_different_offsets() {
        let fix = Fix::new(
            vec![Edit::insertion("b", at(7)), Edit::insertion("a", at(2))],
            Applicability::Safe,
        )
        .expect("insertions at different offsets are accepted");
        assert_eq!(starts(&fix), vec![2, 7]);
    }

    #[test]
    fn overlapping_edits_error_message() {
        assert_eq!(OverlappingEdits.to_string(), "fix edits overlap");
    }

    // RuleCode

    #[test]
    fn rule_code_as_str_returns_the_code() {
        assert_eq!(RuleCode::new("KNR001").as_str(), "KNR001");
    }

    #[test]
    fn rule_code_displays_as_the_code() {
        let code = RuleCode::new("KNR042");
        assert_eq!(code.to_string(), "KNR042");
        assert_eq!(format!("{code}"), "KNR042");
    }

    // DiagnosticKind

    #[test]
    fn syntax_error_kind_has_no_code() {
        assert_eq!(DiagnosticKind::SyntaxError.code(), None);
    }

    #[test]
    fn rule_kind_has_its_code() {
        let code = RuleCode::new("KNR001");
        assert_eq!(DiagnosticKind::Rule(code).code(), Some(code));
    }

    // Diagnostic

    #[test]
    fn syntax_error_diagnostic_has_no_fix() {
        let diagnostic = Diagnostic::syntax_error("Expected an expression", range(6, 7));
        assert_eq!(diagnostic.kind, DiagnosticKind::SyntaxError);
        assert_eq!(diagnostic.message, "Expected an expression");
        assert_eq!(diagnostic.range, range(6, 7));
        assert_eq!(diagnostic.fix, None);
    }

    #[test]
    fn rule_diagnostic_has_no_fix() {
        let code = RuleCode::new("KNR001");
        let diagnostic = Diagnostic::rule(code, "use match", range(0, 20));
        assert_eq!(diagnostic.kind, DiagnosticKind::Rule(code));
        assert_eq!(diagnostic.message, "use match");
        assert_eq!(diagnostic.range, range(0, 20));
        assert_eq!(diagnostic.fix, None);
    }

    #[test]
    fn with_fix_sets_the_fix_and_keeps_the_rest() {
        let code = RuleCode::new("KNR001");
        let fix = Fix::new(vec![Edit::deletion(range(0, 2))], Applicability::Unsafe)
            .expect("a single edit is accepted");
        let diagnostic = Diagnostic::rule(code, "use match", range(0, 20)).with_fix(fix.clone());
        assert_eq!(diagnostic.fix, Some(fix));
        assert_eq!(diagnostic.kind, DiagnosticKind::Rule(code));
        assert_eq!(diagnostic.message, "use match");
        assert_eq!(diagnostic.range, range(0, 20));
    }

    // Fix message

    fn sample_fix() -> Fix {
        Fix::new(
            vec![Edit::deletion(range(0, 2)), Edit::insertion("x", at(5))],
            Applicability::Unsafe,
        )
        .expect("disjoint edits are accepted")
    }

    #[test]
    fn a_new_fix_has_no_message() {
        assert_eq!(sample_fix().message(), None);
    }

    #[test]
    fn with_message_sets_the_message() {
        let fix = sample_fix().with_message("Convert to `match`");
        assert_eq!(fix.message(), Some("Convert to `match`"));
    }

    #[test]
    fn with_message_accepts_an_owned_string() {
        let fix = sample_fix().with_message(String::from("owned title"));
        assert_eq!(fix.message(), Some("owned title"));
    }

    #[test]
    fn with_message_keeps_edits_and_applicability() {
        let plain = sample_fix();
        let titled = plain.clone().with_message("Convert to `match`");
        assert_eq!(titled.edits(), plain.edits());
        assert_eq!(titled.applicability(), plain.applicability());
    }

    #[test]
    fn fixes_differing_only_by_message_are_not_equal() {
        let plain = sample_fix();
        let titled = sample_fix().with_message("Convert to `match`");
        let other = sample_fix().with_message("Something else");
        assert_ne!(plain, titled);
        assert_ne!(titled, other);
    }

    #[test]
    fn fixes_with_the_same_message_are_equal() {
        let first = sample_fix().with_message("Convert to `match`");
        let second = sample_fix().with_message("Convert to `match`");
        assert_eq!(first, second);
    }
}
