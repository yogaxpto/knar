//! The checker, the rule registry, the rules and their fixes.

use std::path::Path;

use knar_diagnostics::{Diagnostic, Location, TextSize};
use knar_python::ast::PySourceType;
use knar_python::parser::parse_unchecked_source;
use knar_python::source_file::LineIndex;
use knar_python::trivia::CommentRanges;

mod checker;
mod fix;
mod registry;
mod rules;
mod settings;
mod suppression;

pub use checker::{CheckOutcome, Checker};
pub use fix::{FixResult, MAX_FIX_ITERATIONS, fix_source, fix_with};
pub use knar_python::ast::PythonVersion;
pub use registry::{FixAvailability, Rule};
pub use settings::{
    ChainOptions, DEFAULT_MIN_BRANCHES, DEFAULT_TARGET_VERSION, LinterSettings, RuleOptions,
    RuleSet,
};

/// Parses `source` once and returns its syntax errors and rule violations, sorted by range
/// start. A `.pyi` path parses as a stub, anything else as Python. Only the rules in
/// `settings.rules` whose minimum Python version is at most the target version run. A rule
/// violation that a `# noqa`, `# knar: ignore[...]` or file-level `# knar: noqa` comment
/// suppresses is left out; syntax errors are never suppressed.
pub fn lint_source(path: &Path, source: &str, settings: &LinterSettings) -> Vec<Diagnostic> {
    let parsed = parse_unchecked_source(source, source_type_of(path));
    let mut diagnostics: Vec<Diagnostic> = parsed
        .errors()
        .iter()
        .map(|error| Diagnostic::syntax_error(error.error.to_string(), error.location))
        .collect();
    let rules: Vec<Rule> = settings
        .rules
        .iter()
        .filter(|rule| rule.min_python_version() <= settings.target_version)
        .collect();
    let comment_ranges = CommentRanges::from(parsed.tokens());
    diagnostics.extend(
        Checker::new(source, &comment_ranges, &rules)
            .with_target_version(settings.target_version)
            .with_rule_options(settings.rule_options)
            .check_module(parsed.syntax())
            .diagnostics,
    );
    suppression::remove_suppressed(&mut diagnostics, source, &comment_ranges);
    diagnostics.sort_by_key(|diagnostic| diagnostic.range.start());
    diagnostics
}

/// How `path` parses: a `.pyi` path is a stub, anything else is Python.
fn source_type_of(path: &Path) -> PySourceType {
    if path.extension().is_some_and(|ext| ext == "pyi") {
        PySourceType::Stub
    } else {
        PySourceType::Python
    }
}

/// Offset to 1-based `Location`, built once per file.
pub struct SourceMap<'a> {
    source: &'a str,
    index: LineIndex,
}

impl<'a> SourceMap<'a> {
    /// Indexes the line starts of `source`.
    pub fn new(source: &'a str) -> Self {
        Self {
            source,
            index: LineIndex::from_source_text(source),
        }
    }

    /// The 1-based row and character column of a byte `offset` into the source.
    pub fn location(&self, offset: TextSize) -> Location {
        let line_column = self.index.line_column(offset, self.source);
        Location {
            row: line_column.line.get(),
            column: line_column.column.get(),
        }
    }
}

#[cfg(test)]
mod tests {
    use knar_diagnostics::DiagnosticKind;
    use knar_python::ast::PySourceType;
    use knar_python::parser::parse_unchecked_source;

    use super::*;

    const INVALID: &str = "if x ==:\n    pass\n";

    fn assert_sorted_by_start(diagnostics: &[Diagnostic]) {
        let starts: Vec<_> = diagnostics.iter().map(|d| d.range.start()).collect();
        let mut sorted = starts.clone();
        sorted.sort();
        assert_eq!(starts, sorted);
    }

    // lint_source

    #[test]
    fn valid_source_has_no_diagnostics() {
        let source = "x = 1\nif x:\n    y = f(x, 2)\n";
        assert!(lint_source(Path::new("a.py"), source, &LinterSettings::default()).is_empty());
    }

    #[test]
    fn empty_source_has_no_diagnostics() {
        assert!(lint_source(Path::new("a.py"), "", &LinterSettings::default()).is_empty());
    }

    #[test]
    fn a_syntax_error_is_reported_as_a_syntax_error() {
        let diagnostics = lint_source(Path::new("a.py"), INVALID, &LinterSettings::default());
        assert!(!diagnostics.is_empty());
        for diagnostic in &diagnostics {
            assert_eq!(diagnostic.kind, DiagnosticKind::SyntaxError);
            assert!(!diagnostic.message.is_empty());
            assert_eq!(diagnostic.fix, None);
        }
    }

    #[test]
    fn syntax_errors_carry_the_parsers_text_and_range() {
        let parsed = parse_unchecked_source(INVALID, PySourceType::Python);
        let diagnostics = lint_source(Path::new("a.py"), INVALID, &LinterSettings::default());
        assert_eq!(diagnostics.len(), parsed.errors().len());
        for (diagnostic, error) in diagnostics.iter().zip(parsed.errors()) {
            assert_eq!(diagnostic.message, error.error.to_string());
            assert_eq!(diagnostic.range, error.location);
        }
    }

    #[test]
    fn two_separate_syntax_errors_are_both_reported_in_order() {
        let source = "if x ==:\n    pass\ny = = 2\n";
        let diagnostics = lint_source(Path::new("a.py"), source, &LinterSettings::default());
        assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
        assert_sorted_by_start(&diagnostics);
        let map = SourceMap::new(source);
        assert_eq!(map.location(diagnostics[0].range.start()).row, 1);
        assert_eq!(map.location(diagnostics[1].range.start()).row, 3);
    }

    #[test]
    fn a_stub_path_parses_stub_syntax() {
        let source = "def f(x: int) -> int: ...\nclass A:\n    x: int\n";
        assert!(lint_source(Path::new("a.pyi"), source, &LinterSettings::default()).is_empty());
    }

    #[test]
    fn a_stub_path_still_reports_syntax_errors() {
        let diagnostics = lint_source(Path::new("pkg/a.pyi"), INVALID, &LinterSettings::default());
        assert!(!diagnostics.is_empty());
        assert!(
            diagnostics
                .iter()
                .all(|d| d.kind == DiagnosticKind::SyntaxError && d.fix.is_none())
        );
    }

    // target version

    const THREE_ARM_CHAIN: &str =
        "if x == 1:\n    pass\nelif x == 2:\n    pass\nelif x == 3:\n    pass\n";

    fn settings_for(target_version: PythonVersion) -> LinterSettings {
        LinterSettings {
            target_version,
            ..LinterSettings::default()
        }
    }

    fn rule_diagnostics(source: &str, target_version: PythonVersion) -> Vec<Diagnostic> {
        lint_source(Path::new("a.py"), source, &settings_for(target_version))
    }

    #[test]
    fn the_default_target_version_is_python_3_10() {
        assert_eq!(DEFAULT_TARGET_VERSION, PythonVersion::PY310);
        assert_eq!(
            LinterSettings::default().target_version,
            DEFAULT_TARGET_VERSION
        );
    }

    #[test]
    fn a_three_arm_chain_is_reported_once_from_python_3_10() {
        for version in [PythonVersion::PY310, PythonVersion::PY314] {
            let diagnostics = rule_diagnostics(THREE_ARM_CHAIN, version);
            assert_eq!(diagnostics.len(), 1, "{version:?}: {diagnostics:?}");
            assert_eq!(
                diagnostics[0].kind,
                DiagnosticKind::Rule(Rule::IfChainToMatch.code())
            );
        }
    }

    #[test]
    fn a_three_arm_chain_is_not_reported_below_python_3_10() {
        for version in [PythonVersion::PY39, PythonVersion::PY37] {
            let diagnostics = rule_diagnostics(THREE_ARM_CHAIN, version);
            assert!(diagnostics.is_empty(), "{version:?}: {diagnostics:?}");
        }
    }

    #[test]
    fn the_default_settings_report_a_three_arm_chain() {
        let diagnostics = lint_source(
            Path::new("a.py"),
            THREE_ARM_CHAIN,
            &LinterSettings::default(),
        );
        assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    }

    #[test]
    fn syntax_errors_are_still_reported_below_python_3_10() {
        for version in [PythonVersion::PY39, PythonVersion::PY37] {
            let diagnostics = rule_diagnostics(INVALID, version);
            assert!(!diagnostics.is_empty(), "{version:?}");
            assert!(
                diagnostics
                    .iter()
                    .all(|d| d.kind == DiagnosticKind::SyntaxError),
                "{version:?}: {diagnostics:?}"
            );
        }
    }

    #[test]
    fn a_chain_and_a_syntax_error_below_python_3_10_report_only_the_syntax_error() {
        let source = format!("{THREE_ARM_CHAIN}y = = 2\n");
        let diagnostics = rule_diagnostics(&source, PythonVersion::PY39);
        assert!(!diagnostics.is_empty());
        assert!(
            diagnostics
                .iter()
                .all(|d| d.kind == DiagnosticKind::SyntaxError),
            "got {diagnostics:?}"
        );
    }

    // rule selection

    const ISINSTANCE_CHAIN: &str = "if isinstance(obj, int):\n    pass\nelif isinstance(obj, str):\n    pass\nelif isinstance(obj, bytes):\n    pass\n";

    fn both_chains() -> String {
        format!("{THREE_ARM_CHAIN}{ISINSTANCE_CHAIN}")
    }

    fn selecting(rules: &[Rule]) -> LinterSettings {
        LinterSettings {
            rules: rules.iter().copied().collect(),
            ..LinterSettings::default()
        }
    }

    fn codes(diagnostics: &[Diagnostic]) -> Vec<&str> {
        diagnostics
            .iter()
            .map(|d| d.kind.code().map_or("syntax error", |code| code.as_str()))
            .collect()
    }

    #[test]
    fn every_rule_reports_by_default() {
        let diagnostics = lint_source(
            Path::new("a.py"),
            &both_chains(),
            &LinterSettings::default(),
        );
        assert_eq!(codes(&diagnostics), ["KNR001", "KNR002"]);
    }

    #[test]
    fn only_the_selected_isinstance_rule_reports() {
        let diagnostics = lint_source(
            Path::new("a.py"),
            &both_chains(),
            &selecting(&[Rule::IsinstanceChainToMatch]),
        );
        assert_eq!(codes(&diagnostics), ["KNR002"]);
    }

    #[test]
    fn only_the_selected_if_chain_rule_reports() {
        let diagnostics = lint_source(
            Path::new("a.py"),
            &both_chains(),
            &selecting(&[Rule::IfChainToMatch]),
        );
        assert_eq!(codes(&diagnostics), ["KNR001"]);
    }

    #[test]
    fn selecting_both_rules_reports_both() {
        let diagnostics = lint_source(
            Path::new("a.py"),
            &both_chains(),
            &selecting(&[Rule::IfChainToMatch, Rule::IsinstanceChainToMatch]),
        );
        assert_eq!(codes(&diagnostics), ["KNR001", "KNR002"]);
    }

    #[test]
    fn an_empty_rule_set_reports_nothing_on_a_valid_source() {
        let diagnostics = lint_source(Path::new("a.py"), &both_chains(), &selecting(&[]));
        assert!(diagnostics.is_empty(), "got {diagnostics:?}");
    }

    #[test]
    fn an_empty_rule_set_still_reports_syntax_errors() {
        let source = format!("{}y = = 2\n", both_chains());
        let diagnostics = lint_source(Path::new("a.py"), &source, &selecting(&[]));
        assert!(!diagnostics.is_empty());
        assert!(
            diagnostics
                .iter()
                .all(|d| d.kind == DiagnosticKind::SyntaxError),
            "got {diagnostics:?}"
        );
    }

    #[test]
    fn a_selected_rule_still_needs_its_minimum_python_version() {
        let settings = LinterSettings {
            target_version: PythonVersion::PY39,
            ..selecting(&[Rule::IsinstanceChainToMatch])
        };
        let diagnostics = lint_source(Path::new("a.py"), &both_chains(), &settings);
        assert!(diagnostics.is_empty(), "got {diagnostics:?}");
    }

    #[test]
    fn a_deselected_rule_is_not_fixed() {
        let settings = selecting(&[Rule::IsinstanceChainToMatch]);
        let result = fix_source(Path::new("a.py"), THREE_ARM_CHAIN, &settings, true);
        assert_eq!(result.fixed, 0);
        assert_eq!(result.source, THREE_ARM_CHAIN);
        assert!(
            result.diagnostics.is_empty(),
            "got {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn a_rule_that_is_not_selected_leaves_its_chain_while_the_selected_rule_is_fixed() {
        let settings = selecting(&[Rule::IsinstanceChainToMatch]);
        let result = fix_source(Path::new("a.py"), &both_chains(), &settings, true);
        assert_eq!(result.fixed, 1);
        assert_eq!(result.introduced_syntax_error, None);
        let expected = format!(
            "{THREE_ARM_CHAIN}match obj:\n    case int():\n        pass\n    case str():\n        pass\n    case bytes():\n        pass\n"
        );
        assert_eq!(result.source, expected);
    }

    #[test]
    fn the_same_chain_is_fixed_when_its_rule_is_selected() {
        let result = fix_source(
            Path::new("a.py"),
            THREE_ARM_CHAIN,
            &LinterSettings::default(),
            true,
        );
        assert_eq!(result.fixed, 1);
        assert_eq!(
            result.source,
            "match x:\n    case 1:\n        pass\n    case 2:\n        pass\n    case 3:\n        pass\n"
        );
    }

    // SourceMap

    #[test]
    fn offset_zero_is_row_one_column_one() {
        let map = SourceMap::new("x = 1\n");
        assert_eq!(
            map.location(TextSize::from(0)),
            Location { row: 1, column: 1 }
        );
    }

    #[test]
    fn a_later_offset_on_the_first_line() {
        let map = SourceMap::new("x = 1\n");
        assert_eq!(
            map.location(TextSize::from(4)),
            Location { row: 1, column: 5 }
        );
    }

    #[test]
    fn the_start_of_line_three_is_column_one() {
        let source = "a\nbb\nccc\n";
        let map = SourceMap::new(source);
        let offset = TextSize::try_from(source.find("ccc").expect("present")).expect("fits");
        assert_eq!(map.location(offset), Location { row: 3, column: 1 });
    }

    #[test]
    fn the_middle_of_a_later_line() {
        let source = "a\nbb\nccc\n";
        let map = SourceMap::new(source);
        let offset = TextSize::try_from(source.find("ccc").expect("present") + 1).expect("fits");
        assert_eq!(map.location(offset), Location { row: 3, column: 2 });
    }

    #[test]
    fn columns_count_characters_not_bytes() {
        let source = "é = 1\n";
        let map = SourceMap::new(source);
        let offset = TextSize::try_from(source.find('=').expect("present")).expect("fits");
        assert_eq!(u32::from(offset), 3, "`é` is two bytes");
        assert_eq!(map.location(offset), Location { row: 1, column: 3 });
    }

    #[test]
    fn offset_at_the_end_of_a_file_without_a_trailing_newline() {
        let source = "ab\ncd";
        let map = SourceMap::new(source);
        let end = TextSize::try_from(source.len()).expect("fits");
        assert_eq!(map.location(end), Location { row: 2, column: 3 });
    }

    #[test]
    fn offset_at_the_end_of_a_file_with_a_trailing_newline() {
        let source = "ab\n";
        let map = SourceMap::new(source);
        let end = TextSize::try_from(source.len()).expect("fits");
        assert_eq!(map.location(end), Location { row: 2, column: 1 });
    }
}
