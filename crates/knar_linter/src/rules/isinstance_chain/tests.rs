//! Tests of KNR002 through `lint_source` and `fix_source`: the rule is named by its code, so
//! these tests do not depend on the names of the rule's own items.

use std::collections::BTreeSet;
use std::path::Path;

use insta::assert_snapshot;
use knar_diagnostics::{Applicability, Diagnostic, DiagnosticKind, Edit};
use knar_python::parser::parse_module;

use crate::{
    ChainOptions, FixResult, LinterSettings, PythonVersion, Rule, RuleOptions, SourceMap,
    fix_source, lint_source,
};

// Helpers

const CODE: &str = "KNR002";

const FIXTURE: &str = include_str!("../../../../../resources/test/fixtures/KNR002.py");

const FIX_MESSAGE: &str = "Convert to `match`";

/// A test source written as a raw string that starts on the line after the opening quotes.
fn text(raw: &str) -> String {
    raw.strip_prefix('\n').unwrap_or(raw).to_string()
}

/// A test source with `»` standing for a tab.
fn tabs(raw: &str) -> String {
    text(raw).replace('»', "\t")
}

fn lint(source: &str) -> Vec<Diagnostic> {
    lint_source(Path::new("a.py"), source, &LinterSettings::default())
}

fn is_knr002(diagnostic: &Diagnostic) -> bool {
    diagnostic
        .kind
        .code()
        .is_some_and(|code| code.as_str() == CODE)
}

/// The KNR002 diagnostics of `source`, which must have no syntax error.
fn rule_diagnostics(source: &str) -> Vec<Diagnostic> {
    let diagnostics = lint(source);
    if let Some(error) = diagnostics.iter().find(|d| d.kind.code().is_none()) {
        panic!("a syntax error is not expected, got {error:?} in:\n{source}");
    }
    diagnostics.into_iter().filter(is_knr002).collect()
}

fn fixed(source: &str, unsafe_fixes: bool) -> FixResult {
    fix_source(
        Path::new("KNR002.py"),
        source,
        &LinterSettings::default(),
        unsafe_fixes,
    )
}

fn message(subject: &str) -> String {
    format!("Convert `isinstance` chain on `{subject}` to `match`")
}

/// `if`/`elif` arms with the given conditions, each with a `pass` body.
fn chain(conditions: &[&str]) -> String {
    let mut source = String::new();
    for (index, condition) in conditions.iter().enumerate() {
        let keyword = if index == 0 { "if" } else { "elif" };
        source.push_str(&format!("{keyword} {condition}:\n    pass\n"));
    }
    source
}

/// A chain on `x` with one `isinstance` arm per class text.
fn isinstance_chain(classes: &[&str]) -> String {
    let conditions: Vec<String> = classes
        .iter()
        .map(|class| format!("isinstance(x, {class})"))
        .collect();
    let conditions: Vec<&str> = conditions.iter().map(String::as_str).collect();
    chain(&conditions)
}

/// The chain every applicability test puts after its module-level statements.
const CHAIN: &str = "\
if isinstance(x, int):
    pass
elif isinstance(x, str):
    pass
elif isinstance(x, bytes):
    pass
";

const CHAIN_MATCH: &str = "\
match x:
    case int():
        pass
    case str():
        pass
    case bytes():
        pass
";

fn offsets(edit: &Edit) -> (usize, usize) {
    (
        usize::from(edit.range.start()),
        usize::from(edit.range.end()),
    )
}

/// `source` with the single edit of the fix of `diagnostic` applied. Panics when the
/// diagnostic has no fix or the fix does not hold exactly one edit.
fn apply_fix(source: &str, diagnostic: &Diagnostic) -> String {
    let fix = diagnostic
        .fix
        .as_ref()
        .unwrap_or_else(|| panic!("a fix is expected on {diagnostic:?} in:\n{source}"));
    assert_eq!(fix.message(), Some(FIX_MESSAGE));
    let [edit] = fix.edits() else {
        panic!("the fix holds exactly one edit, got {:?}", fix.edits());
    };
    assert_eq!(
        edit.range.start(),
        diagnostic.range.start(),
        "the edit starts at the `if` keyword"
    );
    let (start, end) = offsets(edit);
    format!("{}{}{}", &source[..start], edit.content, &source[end..])
}

fn assert_parses(source: &str) {
    if let Err(error) = parse_module(source) {
        panic!("the result does not parse ({error:?}):\n{source}");
    }
}

/// Checks the fix of the `index`-th KNR002 diagnostic: its applicability, and the source
/// after its edit, which must parse.
fn assert_rewrite_at(source: &str, index: usize, applicability: Applicability, expected: &str) {
    let diagnostics = rule_diagnostics(source);
    let diagnostic = diagnostics
        .get(index)
        .unwrap_or_else(|| panic!("no diagnostic {index} in {diagnostics:?} for:\n{source}"));
    let fix = diagnostic
        .fix
        .as_ref()
        .unwrap_or_else(|| panic!("a fix is expected on {diagnostic:?} in:\n{source}"));
    assert_eq!(fix.applicability(), applicability, "for:\n{source}");
    let result = apply_fix(source, diagnostic);
    assert_eq!(result, expected);
    assert_parses(&result);
}

/// The chain is the only KNR002 diagnostic of `source`; checks its fix.
fn assert_rewrite(source: &str, applicability: Applicability, expected: &str) {
    assert_eq!(rule_diagnostics(source).len(), 1, "for:\n{source}");
    assert_rewrite_at(source, 0, applicability, expected);
}

fn assert_safe_rewrite(source: &str, expected: &str) {
    assert_rewrite(source, Applicability::Safe, expected);
}

fn assert_unsafe_rewrite(source: &str, expected: &str) {
    assert_rewrite(source, Applicability::Unsafe, expected);
}

fn assert_display_only_rewrite(source: &str, expected: &str) {
    assert_rewrite(source, Applicability::DisplayOnly, expected);
}

/// The chain is reported and has no fix at all.
fn assert_reported_without_a_fix(source: &str) {
    let diagnostics = rule_diagnostics(source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?} for:\n{source}");
    assert_eq!(diagnostics[0].fix, None, "no fix for:\n{source}");
}

/// The applicability of the fix of the only KNR002 diagnostic of `source`; `None` for no fix.
fn applicability_of(source: &str) -> Option<Applicability> {
    let diagnostics = rule_diagnostics(source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?} for:\n{source}");
    diagnostics[0].fix.as_ref().map(|fix| fix.applicability())
}

fn assert_applicability(source: &str, expected: Applicability) {
    assert_eq!(applicability_of(source), Some(expected), "for:\n{source}");
}

fn assert_not_reported(source: &str) {
    let diagnostics = rule_diagnostics(source);
    assert!(
        diagnostics.is_empty(),
        "not reported, got {diagnostics:?} for:\n{source}"
    );
}

/// `condition` in the first, a middle and the last arm of a three-arm chain, the other arms
/// being plain `isinstance` checks on `x`. The condition is not a supported `isinstance` arm, so
/// it ends the prefix: in the first and the middle arm the prefix is too short and the chain is
/// not reported, in the last arm the prefix of two arms and the `case _:` make three, so the
/// chain is rewritten in part with the condition in the rest.
fn assert_ends_the_prefix_in_any_arm(condition: &str) {
    let first = "isinstance(x, int)";
    let second = "isinstance(x, str)";
    assert_not_reported(&chain(&[condition, first, second]));
    assert_not_reported(&chain(&[first, condition, second]));
    let expected = format!(
        "match x:\n    case int():\n        pass\n    case str():\n        pass\n    case _:\n        if {condition}:\n            pass\n"
    );
    assert_safe_rewrite(&chain(&[first, second, condition]), &expected);
}

// Diagnostics: message, range, how often

#[test]
fn a_chain_of_isinstance_checks_is_a_knr002_diagnostic_of_the_registered_rule() {
    let rule = Rule::from_code(CODE).expect("KNR002 is registered");
    let source = isinstance_chain(&["int", "str", "float"]);
    let diagnostics = lint(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::Rule(rule.code()));
}

#[test]
fn the_message_names_the_subject() {
    let source = isinstance_chain(&["int", "str", "float"]);
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    assert_eq!(
        diagnostic.message,
        "Convert `isinstance` chain on `x` to `match`"
    );
}

#[test]
fn the_message_names_an_attribute_subject() {
    let source = text(
        r#"
if isinstance(self.kind, int):
    pass
elif isinstance(self.kind, str):
    pass
else:
    pass
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    assert_eq!(diagnostic.message, message("self.kind"));
}

#[test]
fn the_message_gives_the_subject_as_canonical_dotted_text() {
    let source = text(
        r#"
if isinstance((obj).kind, int):
    pass
elif isinstance(obj.kind, str):
    pass
elif isinstance((obj.kind), float):
    pass
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    assert_eq!(diagnostic.message, message("obj.kind"));
}

#[test]
fn the_range_is_the_first_header_from_the_if_keyword_through_the_colon() {
    let source = text(
        r#"
def f(value):
    if isinstance(value, int):
        return 1
    elif isinstance(value, str):
        return 2
    else:
        return 3
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    let map = SourceMap::new(&source);
    let start = map.location(diagnostic.range.start());
    let end = map.location(diagnostic.range.end());
    assert_eq!((start.row, start.column), (2, 5));
    assert_eq!((end.row, end.column), (2, 31));
}

#[test]
fn the_range_of_a_header_on_two_lines_ends_at_its_colon() {
    let source = text(
        r#"
if (isinstance(value, int)
        or isinstance(value, str)):
    a()
elif isinstance(value, float):
    b()
else:
    c()
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    let map = SourceMap::new(&source);
    let start = map.location(diagnostic.range.start());
    let end = map.location(diagnostic.range.end());
    assert_eq!((start.row, start.column), (1, 1));
    assert_eq!((end.row, end.column), (2, 36));
}

#[test]
fn a_long_chain_is_reported_once_not_once_per_elif() {
    let source = isinstance_chain(&["int", "str", "float", "bytes", "list", "dict"]);
    let diagnostics = rule_diagnostics(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(usize::from(diagnostics[0].range.start()), 0);
}

#[test]
fn three_arms_with_an_else_are_enough() {
    let source = text(
        r#"
if isinstance(x, int):
    pass
elif isinstance(x, str):
    pass
else:
    pass
"#,
    );
    assert_eq!(rule_diagnostics(&source).len(), 1);
}

#[test]
fn a_chain_nested_in_an_arm_is_reported_on_its_own() {
    let source = text(
        r#"
if isinstance(x, int):
    if isinstance(y, int):
        pass
    elif isinstance(y, str):
        pass
    elif isinstance(y, float):
        pass
elif isinstance(x, str):
    pass
elif isinstance(x, float):
    pass
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
    assert_eq!(diagnostics[0].message, message("x"));
    assert_eq!(diagnostics[1].message, message("y"));
}

#[test]
fn a_chain_in_the_else_branch_is_reported_on_its_own() {
    let source = text(
        r#"
if isinstance(x, int):
    pass
elif isinstance(x, str):
    pass
else:
    if isinstance(x, float):
        pass
    elif isinstance(x, bytes):
        pass
    elif isinstance(x, list):
        pass
"#,
    );
    assert_eq!(rule_diagnostics(&source).len(), 2);
}

#[test]
fn a_two_arm_chain_nested_in_a_reported_chain_does_not_stop_the_outer_one() {
    let source = text(
        r#"
if isinstance(x, int):
    if isinstance(y, int):
        pass
    elif isinstance(y, str):
        pass
elif isinstance(x, str):
    pass
elif isinstance(x, float):
    pass
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(diagnostics[0].message, message("x"));
}

#[test]
fn two_separate_chains_are_each_reported_once_in_order() {
    let first = isinstance_chain(&["int", "str", "float"]);
    let second = isinstance_chain(&["bytes", "list", "dict"]).replace("(x,", "(y,");
    let source = format!("{first}z = 1\n{second}");
    let diagnostics = rule_diagnostics(&source);
    assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
    assert_eq!(diagnostics[0].message, message("x"));
    assert_eq!(diagnostics[1].message, message("y"));
}

// Not reported (check 4): each case has its own test

#[test]
fn fewer_than_three_arms_are_not_reported() {
    assert_not_reported(&chain(&["isinstance(x, int)"]));
    assert_not_reported(&chain(&["isinstance(x, int)", "isinstance(x, str)"]));
    assert_not_reported("if isinstance(x, int):\n    pass\nelse:\n    pass\n");
}

#[test]
fn isinstance_with_keyword_arguments_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, classinfo=float)");
    assert_ends_the_prefix_in_any_arm("isinstance(obj=x, classinfo=float)");
}

#[test]
fn isinstance_with_starred_arguments_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(*args)");
    assert_ends_the_prefix_in_any_arm("isinstance(x, *classes)");
    assert_ends_the_prefix_in_any_arm("isinstance(*args, float)");
}

#[test]
fn isinstance_with_a_number_of_arguments_other_than_two_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance()");
    assert_ends_the_prefix_in_any_arm("isinstance(x)");
    assert_ends_the_prefix_in_any_arm("isinstance(x, float, bytes)");
}

#[test]
fn subjects_that_differ_before_the_last_arm_are_not_reported() {
    assert_not_reported(&chain(&[
        "isinstance(x, int)",
        "isinstance(y, str)",
        "isinstance(x, float)",
    ]));
    assert_not_reported(&chain(&[
        "isinstance(y, int)",
        "isinstance(x, str)",
        "isinstance(x, float)",
    ]));
}

#[test]
fn a_subject_that_differs_in_the_last_arm_ends_the_prefix() {
    let source = chain(&[
        "isinstance(x, int)",
        "isinstance(x, str)",
        "isinstance(y, float)",
    ]);
    let expected = "match x:\n    case int():\n        pass\n    case str():\n        pass\n    case _:\n        if isinstance(y, float):\n            pass\n";
    assert_safe_rewrite(&source, expected);
}

#[test]
fn an_attribute_and_its_root_are_different_subjects() {
    assert_not_reported(&chain(&[
        "isinstance(x, int)",
        "isinstance(x.kind, str)",
        "isinstance(x, float)",
    ]));
    assert_not_reported(&chain(&[
        "isinstance(x.kind, int)",
        "isinstance(x.other, str)",
        "isinstance(x.kind, float)",
    ]));
}

#[test]
fn subjects_that_differ_inside_an_or_of_the_first_arm_are_not_reported() {
    assert_not_reported(&chain(&[
        "isinstance(x, int) or isinstance(y, int)",
        "isinstance(x, str)",
        "isinstance(x, float)",
    ]));
}

#[test]
fn subjects_that_differ_inside_an_or_of_the_last_arm_end_the_prefix() {
    let source = chain(&[
        "isinstance(x, int)",
        "isinstance(x, str)",
        "isinstance(x, float) or isinstance(y, float)",
    ]);
    let expected = "match x:\n    case int():\n        pass\n    case str():\n        pass\n    case _:\n        if isinstance(x, float) or isinstance(y, float):\n            pass\n";
    assert_safe_rewrite(&source, expected);
}

#[test]
fn a_subject_that_is_not_a_name_or_an_attribute_chain_is_not_reported() {
    for subject in [
        "get()",
        "x[0]",
        "get().real",
        "x.method()",
        "x[0].real",
        "(x or y)",
    ] {
        let source = chain(&[
            &format!("isinstance({subject}, int)"),
            &format!("isinstance({subject}, str)"),
            &format!("isinstance({subject}, float)"),
        ]);
        assert_not_reported(&source);
    }
}

#[test]
fn a_second_argument_that_is_a_call_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, type(None))");
    assert_ends_the_prefix_in_any_arm("isinstance(x, get_class())");
}

#[test]
fn a_second_argument_that_is_a_subscript_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, TYPES[0])");
}

#[test]
fn a_starred_item_in_the_tuple_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, (float, *TYPES))");
    assert_ends_the_prefix_in_any_arm("isinstance(x, (*TYPES,))");
}

#[test]
fn a_call_or_subscript_item_in_the_tuple_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, (float, type(None)))");
    assert_ends_the_prefix_in_any_arm("isinstance(x, (float, TYPES[0]))");
}

#[test]
fn a_nested_tuple_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, (float, (list, dict)))");
    assert_ends_the_prefix_in_any_arm("isinstance(x, ((list, dict),))");
}

#[test]
fn an_empty_tuple_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, ())");
}

#[test]
fn a_union_as_the_second_argument_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, float | bytes)");
    assert_ends_the_prefix_in_any_arm("isinstance(x, numbers.Number | bytes)");
    assert_ends_the_prefix_in_any_arm("isinstance(x, (float | bytes))");
    assert_ends_the_prefix_in_any_arm("isinstance(x, (list, float | bytes))");
}

#[test]
fn not_isinstance_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("not isinstance(x, float)");
    assert_ends_the_prefix_in_any_arm("isinstance(x, int) or not isinstance(x, float)");
}

#[test]
fn isinstance_and_another_condition_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, float) and x");
    assert_ends_the_prefix_in_any_arm("x and isinstance(x, float)");
    assert_ends_the_prefix_in_any_arm("isinstance(x, float) and isinstance(x, int)");
}

#[test]
fn an_or_with_an_operand_that_is_not_isinstance_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("isinstance(x, float) or x");
    assert_ends_the_prefix_in_any_arm("isinstance(x, float) or get()");
}

#[test]
fn an_arm_that_is_not_a_call_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("x");
    assert_ends_the_prefix_in_any_arm("isinstance");
    assert_ends_the_prefix_in_any_arm("check(x, float)");
}

#[test]
fn builtins_isinstance_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("builtins.isinstance(x, float)");
    assert_not_reported(&chain(&[
        "builtins.isinstance(x, int)",
        "builtins.isinstance(x, str)",
        "builtins.isinstance(x, float)",
    ]));
}

#[test]
fn a_method_called_isinstance_ends_the_prefix() {
    assert_ends_the_prefix_in_any_arm("self.isinstance(x, float)");
}

#[test]
fn a_target_version_below_3_10_is_not_reported_nor_fixed() {
    let source = isinstance_chain(&["int", "str", "float"]);
    let settings = LinterSettings {
        target_version: PythonVersion::PY39,
        ..LinterSettings::default()
    };
    assert_eq!(lint(&source).len(), 1, "the default target reports it");
    let diagnostics = lint_source(Path::new("a.py"), &source, &settings);
    assert!(diagnostics.is_empty(), "got {diagnostics:?}");
    let result = fix_source(Path::new("a.py"), &source, &settings, true);
    assert_eq!(result.fixed, 0);
    assert_eq!(result.source, source);
}

#[test]
fn target_versions_from_3_10_report_the_chain() {
    let source = isinstance_chain(&["int", "str", "float"]);
    for version in [PythonVersion::PY310, PythonVersion::PY312] {
        let settings = LinterSettings {
            target_version: version,
            ..LinterSettings::default()
        };
        let diagnostics = lint_source(Path::new("a.py"), &source, &settings);
        assert_eq!(diagnostics.len(), 1, "{version:?}");
    }
}

// Mixed chains (check 6): neither rule reports them

fn assert_reported_by_neither_rule(source: &str) {
    let diagnostics = lint(source);
    assert!(
        diagnostics.is_empty(),
        "reported by neither rule, got {diagnostics:?} for:\n{source}"
    );
}

#[test]
fn isinstance_arms_mixed_with_equality_arms_are_reported_by_neither_rule() {
    assert_reported_by_neither_rule(&chain(&["isinstance(x, int)", "x == \"a\"", "x == \"b\""]));
    assert_reported_by_neither_rule(&chain(&[
        "x == \"a\"",
        "isinstance(x, int)",
        "isinstance(x, str)",
    ]));
}

#[test]
fn equality_arms_then_an_isinstance_arm_are_a_knr001_partial_chain_and_not_a_knr002_one() {
    let source = chain(&["x == \"a\"", "x == \"b\"", "isinstance(x, int)"]);
    let diagnostics = lint(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?} for:\n{source}");
    assert_eq!(
        diagnostics[0].kind,
        DiagnosticKind::Rule(Rule::IfChainToMatch.code())
    );
    assert!(rule_diagnostics(&source).is_empty());
}

#[test]
fn an_is_none_arm_after_two_isinstance_arms_is_reported_by_this_rule_alone() {
    let source = chain(&["isinstance(x, int)", "isinstance(x, str)", "x is None"]);
    let diagnostics = lint(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert!(is_knr002(&diagnostics[0]), "got {diagnostics:?}");
}

#[test]
fn isinstance_arms_mixed_with_an_is_none_arm_are_reported_by_neither_rule() {
    assert_reported_by_neither_rule(&chain(&[
        "isinstance(x, int)",
        "x is None",
        "isinstance(x, str)",
    ]));
    assert_reported_by_neither_rule(&chain(&[
        "x is None",
        "isinstance(x, int)",
        "isinstance(x, str)",
    ]));
}

#[test]
fn isinstance_arms_mixed_with_a_membership_arm_are_reported_by_neither_rule() {
    assert_reported_by_neither_rule(&chain(&[
        "isinstance(x, int)",
        "x in (\"a\", \"b\")",
        "isinstance(x, str)",
    ]));
}

#[test]
fn an_isinstance_and_a_comparison_inside_one_or_are_reported_by_neither_rule() {
    assert_reported_by_neither_rule(&chain(&[
        "isinstance(x, int) or x == \"a\"",
        "isinstance(x, str)",
        "isinstance(x, float)",
    ]));
    assert_reported_by_neither_rule(&chain(&[
        "x == \"a\" or isinstance(x, int)",
        "x == \"b\"",
        "x == \"c\"",
    ]));
}

// The fix (check 3): the exact text

#[test]
fn one_class_per_arm_becomes_class_patterns_and_the_else_becomes_a_wildcard() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif isinstance(x, float):
    c()
else:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        a()
    case str():
        b()
    case float():
        c()
    case _:
        d()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_chain_without_an_else_has_no_wildcard_case() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif isinstance(x, float):
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        a()
    case str():
        b()
    case float():
        c()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn the_fix_is_one_edit_over_the_whole_if_statement() {
    let source = "\
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
else:
    c()
y = 1
";
    let diagnostics = rule_diagnostics(source);
    let fix = diagnostics[0].fix.as_ref().expect("a fix is expected");
    assert_eq!(fix.applicability(), Applicability::Safe);
    assert_eq!(fix.message(), Some(FIX_MESSAGE));
    let [edit] = fix.edits() else {
        panic!("one edit is expected, got {:?}", fix.edits());
    };
    let statement_end = source.len() - "y = 1\n".len() - 1;
    assert_eq!(offsets(edit), (0, statement_end));
    assert_eq!(
        edit.content,
        "match x:\n    case int():\n        a()\n    case str():\n        b()\n    case _:\n        c()"
    );
}

#[test]
fn a_tuple_becomes_alternatives_in_source_order() {
    let source = text(
        r#"
if isinstance(x, (int, float)):
    a()
elif isinstance(x, (str, bytes, bytearray)):
    b()
elif isinstance(x, list):
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int() | float():
        a()
    case str() | bytes() | bytearray():
        b()
    case list():
        c()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_one_item_tuple_becomes_one_pattern() {
    let source = isinstance_chain(&["(int,)", "(str,)", "(float,)"]);
    let expected = text(
        r#"
match x:
    case int():
        pass
    case str():
        pass
    case float():
        pass
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn an_or_becomes_alternatives_in_source_order() {
    let source = text(
        r#"
if isinstance(x, int) or isinstance(x, float):
    a()
elif isinstance(x, str) or isinstance(x, bytes) or isinstance(x, bytearray):
    b()
elif isinstance(x, list):
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int() | float():
        a()
    case str() | bytes() | bytearray():
        b()
    case list():
        c()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn an_or_of_tuples_and_classes_flattens_to_one_alternative_list() {
    let source = text(
        r#"
if isinstance(x, (int, float)) or isinstance(x, (complex, bool)):
    a()
elif isinstance(x, str) or isinstance(x, (bytes, bytearray)):
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int() | float() | complex() | bool():
        a()
    case str() | bytes() | bytearray():
        b()
    case _:
        c()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_parenthesised_or_and_a_nested_or_flatten_in_source_order() {
    let source = text(
        r#"
if (isinstance(x, int) or isinstance(x, float)) or isinstance(x, complex):
    a()
elif isinstance(x, str) or (isinstance(x, bytes) or isinstance(x, bytearray)):
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int() | float() | complex():
        a()
    case str() | bytes() | bytearray():
        b()
    case _:
        c()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn an_attribute_subject_is_the_subject_of_the_match() {
    let source = text(
        r#"
if isinstance(obj.kind, int):
    a()
elif isinstance(obj.kind, str):
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match obj.kind:
    case int():
        a()
    case str():
        b()
    case _:
        c()
"#,
    );
    assert_unsafe_rewrite(&source, &expected);
}

#[test]
fn a_parenthesised_attribute_subject_is_written_as_canonical_dotted_text() {
    let source = text(
        r#"
if isinstance((obj).kind, int):
    a()
elif isinstance(obj.kind, str):
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match obj.kind:
    case int():
        a()
    case str():
        b()
    case _:
        c()
"#,
    );
    assert_unsafe_rewrite(&source, &expected);
}

#[test]
fn a_chain_in_a_function_is_indented_one_level_deeper_and_the_rest_is_kept() {
    let source = text(
        r#"
def describe(value):
    before = 1
    if isinstance(value, int):
        return "int"
    elif isinstance(value, (str, bytes)):
        total = 0
        for index in range(3):
            total += index
        return total
    else:
        return "other"
    after = 2
"#,
    );
    let expected = text(
        r#"
def describe(value):
    before = 1
    match value:
        case int():
            return "int"
        case str() | bytes():
            total = 0
            for index in range(3):
                total += index
            return total
        case _:
            return "other"
    after = 2
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_chain_in_a_method_is_indented_by_its_own_depth() {
    let source = text(
        r#"
class Describer:
    def describe(self, value):
        if isinstance(value, int):
            return "int"
        elif isinstance(value, str):
            return "str"
        else:
            return "other"
"#,
    );
    let expected = text(
        r#"
class Describer:
    def describe(self, value):
        match value:
            case int():
                return "int"
            case str():
                return "str"
            case _:
                return "other"
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_chain_indented_by_tabs_keeps_its_tabs() {
    let source = tabs(
        r#"
def f(x):
»if isinstance(x, int):
»»return 1
»elif isinstance(x, (str, bytes)):
»»return 2
»else:
»»return 3
"#,
    );
    let expected = tabs(
        r#"
def f(x):
»match x:
»»case int():
»»»return 1
»»case str() | bytes():
»»»return 2
»»case _:
»»»return 3
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_chain_indented_by_a_tab_with_bodies_by_a_tab_and_spaces_keeps_the_tab_first() {
    let source = tabs(
        r#"
def f(x):
»if isinstance(x, int):
»    return 1
»elif isinstance(x, str):
»    return 2
»else:
»    return 3
"#,
    );
    let expected = tabs(
        r#"
def f(x):
»match x:
»    case int():
»        return 1
»    case str():
»        return 2
»    case _:
»        return 3
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_crlf_file_gets_crlf_line_endings_only() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, (str, bytes)):
    b()
else:
    c()
"#,
    )
    .replace('\n', "\r\n");
    let expected = text(
        r#"
match x:
    case int():
        a()
    case str() | bytes():
        b()
    case _:
        c()
"#,
    )
    .replace('\n', "\r\n");
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    let content = &diagnostic.fix.as_ref().expect("a fix is expected").edits()[0].content;
    assert_eq!(
        content.matches('\n').count(),
        content.matches("\r\n").count(),
        "a bare line feed in {content:?}"
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_comment_line_in_a_body_and_a_comment_after_a_colon_are_kept() {
    let source = text(
        r#"
def f(x):
    if isinstance(x, int):  # int
        # an int
        return 1
    # between the arms
    elif isinstance(x, str):
        return 2  # a str
    else:  # anything else
        return 3
"#,
    );
    let expected = text(
        r#"
def f(x):
    match x:
        case int():  # int
            # an int
            return 1
        # between the arms
        case str():
            return 2  # a str
        case _:  # anything else
            return 3
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_parenthesised_dotted_class_is_written_as_canonical_dotted_text() {
    let source = text(
        r#"
if isinstance(x, (mod).C):
    a()
elif isinstance(x, (mod.sub).D):
    b()
elif isinstance(x, (mod).sub.E):
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case mod.C():
        a()
    case mod.sub.D():
        b()
    case mod.sub.E():
        c()
"#,
    );
    assert_unsafe_rewrite(&source, &expected);
}

#[test]
fn a_parenthesised_dotted_class_in_a_tuple_is_written_without_parentheses() {
    let source = text(
        r#"
if isinstance(x, ((mod).C, int)):
    a()
elif isinstance(x, str):
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case mod.C() | int():
        a()
    case str():
        b()
    case _:
        c()
"#,
    );
    assert_unsafe_rewrite(&source, &expected);
}

#[test]
fn a_chain_nested_in_an_arm_is_moved_verbatim_by_the_outer_fix() {
    let source = text(
        r#"
if isinstance(x, int):
    if isinstance(y, int):
        a()
    elif isinstance(y, str):
        b()
    else:
        c()
elif isinstance(x, str):
    d()
else:
    e()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        if isinstance(y, int):
            a()
        elif isinstance(y, str):
            b()
        else:
            c()
    case str():
        d()
    case _:
        e()
"#,
    );
    assert_eq!(rule_diagnostics(&source).len(), 2);
    assert_rewrite_at(&source, 0, Applicability::Safe, &expected);
}

#[test]
fn a_fixed_chain_is_a_reparsed_match_statement() {
    let source = isinstance_chain(&["int", "str", "float"]);
    let diagnostics = rule_diagnostics(&source);
    let result = apply_fix(&source, &diagnostics[0]);
    assert!(result.starts_with("match x:\n    case int():\n"));
    assert_parses(&result);
    assert!(rule_diagnostics(&result).is_empty());
}

// Applicability (check 5): the bound-anywhere forms

/// Statements that bind the name `{n}`, one syntactic form each.
const BINDING_FORMS: &[(&str, &str)] = &[
    ("assignment", "{n} = 1\n"),
    ("tuple assignment", "other, {n} = 1, 2\n"),
    ("starred assignment", "other, *{n} = 1, 2\n"),
    ("annotated assignment", "{n}: object = 1\n"),
    ("augmented assignment", "{n} += 1\n"),
    ("del", "del {n}\n"),
    ("for target", "for {n} in range(3):\n    pass\n"),
    ("comprehension target", "values = [1 for {n} in range(3)]\n"),
    ("with as", "with open(\"f\") as {n}:\n    pass\n"),
    (
        "except as",
        "try:\n    pass\nexcept Exception as {n}:\n    pass\n",
    ),
    ("walrus", "({n} := 1)\n"),
    ("import", "import {n}\n"),
    ("dotted import", "import {n}.sub\n"),
    ("import as", "import os as {n}\n"),
    ("from import", "from m import {n}\n"),
    ("from import as", "from m import other as {n}\n"),
    ("def", "def {n}():\n    pass\n"),
    ("async def", "async def {n}():\n    pass\n"),
    (
        "class in a function",
        "def f():\n    class {n}:\n        pass\n",
    ),
    ("parameter", "def f({n}):\n    pass\n"),
    ("star parameter", "def f(*{n}):\n    pass\n"),
    ("double star parameter", "def f(**{n}):\n    pass\n"),
    ("keyword-only parameter", "def f(*, {n}):\n    pass\n"),
    ("positional-only parameter", "def f({n}, /):\n    pass\n"),
    ("lambda parameter", "f = lambda {n}: 0\n"),
    ("global", "def f():\n    global {n}\n"),
    ("nonlocal", "def f():\n    def g():\n        nonlocal {n}\n"),
    ("capture pattern", "match v:\n    case {n}:\n        pass\n"),
    (
        "star capture pattern",
        "match v:\n    case [*{n}]:\n        pass\n",
    ),
    (
        "mapping capture pattern",
        "match v:\n    case {**{n}}:\n        pass\n",
    ),
    (
        "as pattern",
        "match v:\n    case [1] as {n}:\n        pass\n",
    ),
    ("function type parameter", "def f[{n}]():\n    pass\n"),
    ("class type parameter", "class C[{n}]:\n    pass\n"),
    ("type alias", "type {n} = str\n"),
    ("builtins attribute store", "builtins.{n} = 1\n"),
    ("builtins attribute del", "del builtins.{n}\n"),
    ("__builtins__ attribute store", "__builtins__.{n} = 1\n"),
    (
        "__builtins__ subscript store",
        "__builtins__[\"{n}\"] = 1\n",
    ),
    ("__builtins__ subscript del", "del __builtins__[\"{n}\"]\n"),
    (
        "__builtins__ subscript augmented store",
        "__builtins__[\"{n}\"] += 1\n",
    ),
    (
        "__builtins__ subscript tuple target",
        "__builtins__[\"{n}\"], y = 1, 2\n",
    ),
    (
        "__builtins__ subscript for target",
        "for __builtins__[\"{n}\"] in range(3):\n    pass\n",
    ),
    (
        "__builtins__ subscript with an implicitly concatenated key",
        "__builtins__[\"{n}\" \"\"] = 1\n",
    ),
    (
        "builtins dict subscript store",
        "builtins.__dict__[\"{n}\"] = 1\n",
    ),
    (
        "builtins dict subscript del",
        "del builtins.__dict__[\"{n}\"]\n",
    ),
    (
        "__builtins__ dict subscript store",
        "__builtins__.__dict__[\"{n}\"] = 1\n",
    ),
    ("vars subscript store", "vars(builtins)[\"{n}\"] = 1\n"),
    ("vars subscript del", "del vars(builtins)[\"{n}\"]\n"),
    (
        "imported alias attribute store",
        "import builtins as b\nb.{n} = 1\n",
    ),
    (
        "imported alias attribute del",
        "import builtins as b\ndel b.{n}\n",
    ),
    (
        "assigned alias attribute store",
        "b = builtins\nb.{n} = 1\n",
    ),
    (
        "assigned alias attribute augmented store",
        "b = builtins\nb.{n} += 1\n",
    ),
    (
        "alias of __builtins__",
        "b = __builtins__\nb[\"{n}\"] = 1\n",
    ),
    ("alias of an alias", "b = builtins\nc = b\nc.{n} = 1\n"),
    (
        "alias defined after the alias that copies it",
        "c = b\nb = builtins\nc.{n} = 1\n",
    ),
    ("walrus alias", "(b := builtins)\nb.{n} = 1\n"),
    ("annotated alias", "b: object = builtins\nb.{n} = 1\n"),
    (
        "alias defined after the store, in a later function",
        "def f():\n    b.{n} = 1\n\n\ndef g():\n    b = builtins\n",
    ),
    (
        "alias statement inside a function",
        "def f():\n    b = builtins\n    b.{n} = 1\n",
    ),
    (
        "vars alias subscript store",
        "d = vars(builtins)\nd[\"{n}\"] = 1\n",
    ),
    (
        "module dict alias subscript store",
        "d = builtins.__dict__\nd[\"{n}\"] = 1\n",
    ),
    (
        "walrus namespace alias subscript store",
        "(d := vars(builtins))\nd[\"{n}\"] = 1\n",
    ),
    ("setattr on builtins", "setattr(builtins, \"{n}\", 1)\n"),
    (
        "setattr on an alias",
        "import builtins as b\nsetattr(b, \"{n}\", 1)\n",
    ),
    (
        "setattr with an implicitly concatenated name",
        "setattr(builtins, \"{n}\" \"\", 1)\n",
    ),
    (
        "delattr on __builtins__",
        "delattr(__builtins__, \"{n}\")\n",
    ),
];

fn binding(form: &str, name: &str) -> String {
    form.replace("{n}", name)
}

#[test]
fn a_builtin_used_by_the_chain_and_bound_in_the_module_makes_the_fix_unsafe() {
    for (label, form) in BINDING_FORMS {
        let source = format!("{}{CHAIN}", binding(form, "int"));
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Unsafe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn every_builtin_of_the_list_is_safe_when_unbound() {
    let classes = [
        "int",
        "str",
        "bytes",
        "float",
        "complex",
        "bool",
        "list",
        "tuple",
        "dict",
        "set",
        "frozenset",
        "bytearray",
        "type",
        "object",
    ];
    for class in classes {
        let source = isinstance_chain(&[class, "str", "bytes"]);
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Safe),
            "{class}"
        );
    }
}

#[test]
fn every_builtin_of_the_list_is_unsafe_when_bound() {
    let classes = [
        "int",
        "str",
        "bytes",
        "float",
        "complex",
        "bool",
        "list",
        "tuple",
        "dict",
        "set",
        "frozenset",
        "bytearray",
        "type",
        "object",
    ];
    for class in classes {
        let source = format!(
            "{class} = 1\n{}",
            isinstance_chain(&[class, "str", "bytes"])
        );
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Unsafe),
            "{class}"
        );
    }
}

#[test]
fn a_builtin_in_a_tuple_and_in_an_or_is_unsafe_when_bound() {
    let tuple = text(
        r#"
float = 1
if isinstance(x, (str, float)):
    pass
elif isinstance(x, bytes):
    pass
elif isinstance(x, list):
    pass
"#,
    );
    let or = text(
        r#"
float = 1
if isinstance(x, str) or isinstance(x, float):
    pass
elif isinstance(x, bytes):
    pass
elif isinstance(x, list):
    pass
"#,
    );
    assert_applicability(&tuple, Applicability::Unsafe);
    assert_applicability(&or, Applicability::Unsafe);
}

#[test]
fn binding_a_builtin_the_chain_does_not_use_keeps_the_fix_safe() {
    for (label, form) in BINDING_FORMS {
        let source = format!("{}{CHAIN}", binding(form, "float"));
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Safe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn a_builtin_redefined_by_exactly_one_plain_module_level_class_is_a_safe_class() {
    let source = format!("class int:\n    pass\n\n\n{CHAIN}");
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn a_builtin_redefined_by_two_classes_is_unsafe() {
    let source = format!("class int:\n    pass\n\n\nclass int:\n    pass\n\n\n{CHAIN}");
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn isinstance_bound_in_the_module_gives_a_display_only_fix_with_the_rewrite_attached() {
    for (label, form) in BINDING_FORMS {
        let source = format!("{}{CHAIN}", binding(form, "isinstance"));
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1, "{label}: {diagnostics:?}\n{source}");
        let fix = diagnostics[0]
            .fix
            .as_ref()
            .unwrap_or_else(|| panic!("{label}: the rewrite is attached to:\n{source}"));
        assert_eq!(fix.applicability(), Applicability::DisplayOnly, "{label}");
        let [edit] = fix.edits() else {
            panic!("{label}: one edit is expected, got {:?}", fix.edits());
        };
        assert_eq!(edit.content, CHAIN_MATCH.trim_end(), "{label}");
    }
}

#[test]
fn a_module_level_class_named_isinstance_gives_a_display_only_fix() {
    let source = format!("class isinstance:\n    pass\n\n\n{CHAIN}");
    assert_applicability(&source, Applicability::DisplayOnly);
}

#[test]
fn isinstance_bound_after_the_chain_gives_a_display_only_fix() {
    let source = format!("{CHAIN}isinstance = print\n");
    assert_display_only_rewrite(&source, &format!("{CHAIN_MATCH}isinstance = print\n"));
}

#[test]
fn a_star_import_makes_the_fix_unsafe() {
    let source = format!("from m import *\n{CHAIN}");
    assert_unsafe_rewrite(&source, &format!("from m import *\n{CHAIN_MATCH}"));
}

#[test]
fn a_star_import_makes_a_safe_class_unsafe_too() {
    let source = format!(
        "from m import *\n\n\nclass Shape:\n    pass\n\n\n{}",
        isinstance_chain(&["Shape", "str", "bytes"])
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_star_import_inside_a_block_makes_the_fix_unsafe() {
    let source = format!("try:\n    from m import *\nexcept ImportError:\n    pass\n{CHAIN}");
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_star_import_and_a_bound_isinstance_give_a_display_only_fix() {
    let source = format!("from m import *\nisinstance = print\n{CHAIN}");
    assert_applicability(&source, Applicability::DisplayOnly);
}

// Applicability: builtins patched in a way that names no single builtin

/// Statements that may rebind any builtin, so no builtin of any chain is proven: one form each.
const EVERY_BUILTIN_REBOUND_FORMS: &[(&str, &str)] = &[
    ("non-constant subscript key", "__builtins__[name] = 1\n"),
    ("non-constant vars subscript key", "vars(builtins)[k] = 1\n"),
    (
        "non-constant module dict subscript key",
        "builtins.__dict__[k] = 1\n",
    ),
    ("f-string subscript key", "__builtins__[f\"in{t}\"] = 1\n"),
    ("numeric subscript key", "__builtins__[0] = 1\n"),
    ("non-constant subscript del", "del __builtins__[k]\n"),
    (
        "non-constant subscript augmented store",
        "__builtins__[k] += 1\n",
    ),
    (
        "non-constant subscript in a tuple target",
        "__builtins__[k], y = 1, 2\n",
    ),
    (
        "non-constant key on an alias namespace",
        "d = vars(builtins)\nd[k] = 1\n",
    ),
    (
        "setattr with a variable name",
        "setattr(builtins, name, 1)\n",
    ),
    (
        "setattr with an f-string name",
        "setattr(builtins, f\"in{t}\", 1)\n",
    ),
    (
        "setattr on an alias with a variable name",
        "import builtins as b\nsetattr(b, name, 1)\n",
    ),
    ("delattr with a variable name", "delattr(builtins, name)\n"),
    (
        "setattr with a starred argument",
        "setattr(builtins, *rest)\n",
    ),
    (
        "update on __builtins__",
        "__builtins__.update({\"x\": 1})\n",
    ),
    (
        "update on the module dict",
        "builtins.__dict__.update(other)\n",
    ),
    (
        "setdefault on vars",
        "vars(builtins).setdefault(\"x\", 1)\n",
    ),
    ("pop on vars", "vars(builtins).pop(\"x\")\n"),
    ("popitem on __builtins__", "__builtins__.popitem()\n"),
    ("clear on the module dict", "builtins.__dict__.clear()\n"),
    (
        "__setitem__ on __builtins__",
        "__builtins__.__setitem__(\"x\", 1)\n",
    ),
    ("__delitem__ on vars", "vars(builtins).__delitem__(\"x\")\n"),
    (
        "update on an alias namespace",
        "d = vars(builtins)\nd.update(other)\n",
    ),
    (
        "update on the dict of an alias",
        "import builtins as b\nb.__dict__.update(other)\n",
    ),
    (
        "__setattr__ on builtins",
        "builtins.__setattr__(\"x\", 1)\n",
    ),
    (
        "__delattr__ on an alias",
        "b = builtins\nb.__delattr__(\"x\")\n",
    ),
    (
        "module dict augmented assignment",
        "builtins.__dict__ |= {}\n",
    ),
    ("module dict assignment", "builtins.__dict__ = {}\n"),
    ("module dict del", "del builtins.__dict__\n"),
    (
        "__builtins__ module dict assignment",
        "__builtins__.__dict__ = {}\n",
    ),
    ("__builtins__ assignment", "__builtins__ = {\"x\": 1}\n"),
    (
        "__builtins__ rebound to a copy with a fake isinstance",
        "__builtins__ = {**vars(builtins), \"isinstance\": fake}\n",
    ),
    ("__builtins__ augmented assignment", "__builtins__ += 1\n"),
    (
        "__builtins__ annotated assignment",
        "__builtins__: dict = {}\n",
    ),
    ("__builtins__ del", "del __builtins__\n"),
    ("__builtins__ import", "import __builtins__\n"),
    ("__builtins__ import as", "import x as __builtins__\n"),
    ("__builtins__ from import", "from m import __builtins__\n"),
    (
        "__builtins__ from import as",
        "from m import y as __builtins__\n",
    ),
    ("__builtins__ def", "def __builtins__():\n    pass\n"),
    ("__builtins__ class", "class __builtins__:\n    pass\n"),
    ("__builtins__ parameter", "def f(__builtins__):\n    pass\n"),
    ("__builtins__ global", "def f():\n    global __builtins__\n"),
    (
        "__builtins__ for target",
        "for __builtins__ in range(3):\n    pass\n",
    ),
    ("__builtins__ walrus", "(__builtins__ := {})\n"),
    (
        "__builtins__ with as",
        "with open(\"f\") as __builtins__:\n    pass\n",
    ),
    (
        "__builtins__ lambda parameter",
        "f = lambda __builtins__: 0\n",
    ),
];

#[test]
fn a_patch_naming_no_single_builtin_gives_every_builtin_chain_a_display_only_fix() {
    for (label, form) in EVERY_BUILTIN_REBOUND_FORMS {
        let source = format!("{form}{CHAIN}");
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::DisplayOnly),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn a_patch_naming_no_single_builtin_gives_a_safe_class_chain_a_display_only_fix() {
    for (label, form) in EVERY_BUILTIN_REBOUND_FORMS {
        let source = format!(
            "{form}\n\nclass Shape:\n    pass\n\n\n{}",
            class_chain("Shape")
        );
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::DisplayOnly),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn a_patch_naming_no_single_builtin_gives_every_builtin_type_a_display_only_fix() {
    for class in [
        "int",
        "str",
        "bytes",
        "float",
        "complex",
        "bool",
        "list",
        "tuple",
        "dict",
        "set",
        "frozenset",
        "bytearray",
        "type",
        "object",
    ] {
        let source = format!(
            "__builtins__[name] = 1\n{}",
            isinstance_chain(&[class, "str", "bytes"])
        );
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::DisplayOnly),
            "{class}"
        );
    }
}

#[test]
fn a_patch_naming_no_single_builtin_keeps_the_rewrite_attached_to_the_display_only_fix() {
    for (label, form) in EVERY_BUILTIN_REBOUND_FORMS {
        let source = format!("{form}{CHAIN}");
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1, "{label}: {diagnostics:?}\n{source}");
        let fix = diagnostics[0]
            .fix
            .as_ref()
            .unwrap_or_else(|| panic!("{label}: the rewrite is attached to:\n{source}"));
        assert_eq!(fix.applicability(), Applicability::DisplayOnly, "{label}");
        let [edit] = fix.edits() else {
            panic!("{label}: one edit is expected, got {:?}", fix.edits());
        };
        assert_eq!(edit.content, CHAIN_MATCH.trim_end(), "{label}");
    }
}

#[test]
fn a_patch_naming_no_single_builtin_beats_an_unsafe_class() {
    let source = format!(
        "__builtins__[name] = 1\n{}",
        isinstance_chain(&["int", "numbers.Number", "str"])
    );
    assert_applicability(&source, Applicability::DisplayOnly);
}

#[test]
fn a_rebound_builtins_namespace_is_never_fixed_by_a_plain_or_an_unsafe_run() {
    let source = format!("__builtins__ = {{**vars(builtins), \"isinstance\": fake}}\n\n\n{CHAIN}");
    for unsafe_fixes in [false, true] {
        let result = fixed(&source, unsafe_fixes);
        assert_eq!(result.fixed, 0, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(result.source, source, "unsafe_fixes {unsafe_fixes}");
    }
}

#[test]
fn a_builtin_patched_by_a_subscript_store_is_never_fixed_by_a_plain_run() {
    let source = format!("__builtins__[\"int\"] = (bool, str)\n\n\n{CHAIN}");

    let plain = fixed(&source, false);
    assert_eq!(plain.fixed, 0);
    assert_eq!(plain.source, source);

    let with_unsafe = fixed(&source, true);
    assert_eq!(with_unsafe.fixed, 1);
    assert!(with_unsafe.source.contains("match x:"));
}

/// Statements that read the builtins, or store somewhere else, and so change no result.
const HARMLESS_FORMS: &[(&str, &str)] = &[
    ("import builtins as an alias", "import builtins as b\n"),
    (
        "alias attribute load",
        "import builtins as b\nvalue = b.int\n",
    ),
    ("builtins attribute load", "value = builtins.int\n"),
    ("__builtins__ get", "value = __builtins__.get(\"int\")\n"),
    ("__builtins__ keys", "names = __builtins__.keys()\n"),
    ("__builtins__ copy", "copied = __builtins__.copy()\n"),
    (
        "__builtins__ subscript load",
        "value = __builtins__[\"int\"]\n",
    ),
    (
        "module dict subscript load",
        "value = builtins.__dict__[\"int\"]\n",
    ),
    ("vars print", "print(vars(builtins))\n"),
    ("vars get", "value = vars(builtins).get(\"int\")\n"),
    (
        "alias namespace reads",
        "d = vars(builtins)\nvalue = d[\"int\"]\nother = d.get(\"str\")\n",
    ),
    (
        "hasattr on builtins",
        "value = hasattr(builtins, \"int\")\n",
    ),
    (
        "getattr on builtins",
        "value = getattr(builtins, \"int\")\n",
    ),
    (
        "subscript store on an unrelated dict",
        "d = {}\nd[\"int\"] = 1\n",
    ),
    (
        "subscript store on a parameter",
        "def f(d):\n    d[\"int\"] = 1\n",
    ),
    ("update on an unrelated dict", "d = {}\nd.update(other)\n"),
    (
        "setattr on an unrelated object",
        "setattr(obj, \"int\", 1)\n",
    ),
    ("delattr on an unrelated object", "delattr(obj, \"int\")\n"),
    (
        "setattr with the builtins as the value",
        "setattr(obj, \"int\", builtins)\n",
    ),
    (
        "subscript store on the vars of another object",
        "vars(other)[\"int\"] = 1\n",
    ),
    (
        "subscript store on vars of nothing",
        "vars()[\"int\"] = 1\n",
    ),
    (
        "subscript store on the dict of another object",
        "obj.__dict__[\"int\"] = 1\n",
    ),
    (
        "update on the vars of another object",
        "vars(other).update({\"int\": 1})\n",
    ),
    (
        "subscript store on a copy of the builtins namespace",
        "copied = dict(vars(builtins))\ncopied[\"int\"] = 1\n",
    ),
    (
        "attribute store on a copy of a builtins attribute",
        "target = builtins.int\ntarget.x = 1\n",
    ),
    (
        "attribute store on another object",
        "obj.int = 1\nobj.__dict__ = {}\n",
    ),
];

#[test]
fn reading_the_builtins_or_storing_elsewhere_keeps_the_fix_safe() {
    for (label, form) in HARMLESS_FORMS {
        let source = format!("{form}{CHAIN}");
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Safe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn reading_the_builtins_or_storing_elsewhere_keeps_a_safe_class_safe() {
    for (label, form) in HARMLESS_FORMS {
        let source = format!(
            "{form}\n\nclass Shape:\n    pass\n\n\n{}",
            class_chain("Shape")
        );
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Safe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn an_import_of_builtins_as_an_alias_keeps_the_rewrite_applied_by_a_plain_run() {
    let source = format!("import builtins as b\nvalue = b.int\n\n\n{CHAIN}");

    let result = fixed(&source, false);

    assert_eq!(result.fixed, 1);
    assert!(result.source.contains("match x:"));
}

// Applicability: safe classes

fn class_chain(class: &str) -> String {
    isinstance_chain(&[class, "str", "bytes"])
}

/// Where a class named `Shape` may sit at module scope.
const MODULE_LEVEL_CLASS_FORMS: &[(&str, &str)] = &[
    ("module body", "class Shape:\n    pass\n"),
    ("with a base", "class Shape(Base):\n    pass\n"),
    (
        "with several bases",
        "class Shape(Base, Mixin):\n    pass\n",
    ),
    ("in an if", "if cond:\n    class Shape:\n        pass\n"),
    (
        "in an elif",
        "if a:\n    pass\nelif b:\n    class Shape:\n        pass\n",
    ),
    (
        "in an else",
        "if a:\n    pass\nelse:\n    class Shape:\n        pass\n",
    ),
    (
        "in a try",
        "try:\n    class Shape:\n        pass\nexcept ImportError:\n    pass\n",
    ),
    (
        "in an except",
        "try:\n    pass\nexcept ImportError:\n    class Shape:\n        pass\n",
    ),
    (
        "in a try else",
        "try:\n    pass\nexcept ImportError:\n    pass\nelse:\n    class Shape:\n        pass\n",
    ),
    (
        "in a finally",
        "try:\n    pass\nfinally:\n    class Shape:\n        pass\n",
    ),
    ("in a with", "with ctx:\n    class Shape:\n        pass\n"),
    (
        "in a for",
        "for item in items:\n    class Shape:\n        pass\n",
    ),
    (
        "in a while",
        "while cond:\n    class Shape:\n        pass\n",
    ),
    (
        "in a match",
        "match v:\n    case 1:\n        class Shape:\n            pass\n",
    ),
    (
        "in nested blocks",
        "if a:\n    try:\n        with ctx:\n            class Shape:\n                pass\n    except E:\n        pass\n",
    ),
];

#[test]
fn a_safe_class_gives_a_safe_fix() {
    for (label, form) in MODULE_LEVEL_CLASS_FORMS {
        let source = format!("{form}\n\n{}", class_chain("Shape"));
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Safe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn a_safe_class_defined_after_the_chain_gives_a_safe_fix() {
    let source = format!("{}\n\nclass Shape:\n    pass\n", class_chain("Shape"));
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn a_chain_in_a_function_with_a_safe_class_gives_a_safe_fix() {
    let source = text(
        r#"
class Shape:
    pass


def f(x):
    if isinstance(x, Shape):
        return 1
    elif isinstance(x, str):
        return 2
    else:
        return 3
"#,
    );
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn several_safe_classes_and_builtins_give_a_safe_fix() {
    let source = format!(
        "class Shape:\n    pass\n\n\nclass Circle(Shape):\n    pass\n\n\n{}",
        isinstance_chain(&["Circle", "Shape", "int"])
    );
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn a_safe_class_gives_the_exact_rewrite() {
    let source = text(
        r#"
class Shape:
    pass


if isinstance(x, Shape):
    a()
elif isinstance(x, (int, str)):
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
class Shape:
    pass


match x:
    case Shape():
        a()
    case int() | str():
        b()
    case _:
        c()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_decorated_class_gives_an_unsafe_fix() {
    let source = format!(
        "@deco\nclass Shape:\n    pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
    let source = format!(
        "@deco(1)\n@other\nclass Shape:\n    pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_class_with_a_metaclass_gives_an_unsafe_fix() {
    let source = format!(
        "class Shape(metaclass=Meta):\n    pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
    let source = format!(
        "class Shape(Base, metaclass=Meta):\n    pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_class_with_any_keyword_argument_gives_an_unsafe_fix() {
    let source = format!(
        "class Shape(Base, flag=True):\n    pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_class_bound_twice_gives_an_unsafe_fix() {
    let source = format!(
        "class Shape:\n    pass\n\n\nclass Shape:\n    pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_class_bound_in_two_branches_gives_an_unsafe_fix() {
    let source = format!(
        "if cond:\n    class Shape:\n        pass\nelse:\n    class Shape:\n        pass\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_class_defined_in_a_function_gives_an_unsafe_fix() {
    let source = text(
        r#"
def f(x):
    class Shape:
        pass

    if isinstance(x, Shape):
        return 1
    elif isinstance(x, str):
        return 2
    else:
        return 3
"#,
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_class_defined_in_a_function_gives_an_unsafe_fix_even_for_a_chain_elsewhere() {
    let source = format!(
        "def make():\n    class Shape:\n        pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_class_defined_in_a_function_inside_a_module_level_block_gives_an_unsafe_fix() {
    let source = format!(
        "if cond:\n    def make():\n        class Shape:\n            pass\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_class_defined_in_a_class_body_gives_an_unsafe_fix() {
    let source = format!(
        "class Outer:\n    class Shape:\n        pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_class_defined_in_a_method_gives_an_unsafe_fix() {
    let source = format!(
        "class Outer:\n    def method(self):\n        class Shape:\n            pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_safe_class_rebound_by_any_other_form_gives_an_unsafe_fix() {
    for (label, form) in BINDING_FORMS {
        let source = format!(
            "class Shape:\n    pass\n\n\n{}{}",
            binding(form, "Shape"),
            class_chain("Shape")
        );
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Unsafe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn a_safe_class_rebound_by_an_assignment_an_import_or_a_parameter_gives_an_unsafe_fix() {
    let class = "class Shape:\n    pass\n\n\n";
    let rebinds = [
        "Shape = None\n",
        "from m import Shape\n",
        "import Shape\n",
        "def f(Shape):\n    pass\n",
        "def f():\n    Shape = 1\n",
    ];
    for rebind in rebinds {
        let source = format!("{class}{rebind}{}", class_chain("Shape"));
        assert_applicability(&source, Applicability::Unsafe);
    }
}

#[test]
fn binding_another_name_keeps_a_safe_class_safe() {
    let source = format!(
        "class Shape:\n    pass\n\n\nOther = 1\n\n\ndef f(Point):\n    pass\n\n\n{}",
        class_chain("Shape")
    );
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn a_safe_class_at_the_first_position_of_a_tuple_gives_a_safe_fix() {
    let source = format!(
        "class Shape:\n    pass\n\n\n{}",
        isinstance_chain(&["(Shape, int)", "str", "bytes"])
    );
    assert_applicability(&source, Applicability::Safe);
    let source = format!(
        "class Shape:\n    pass\n\n\n{}",
        isinstance_chain(&["(Shape, int, str)", "bytes", "list"])
    );
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn a_safe_class_at_the_second_position_of_a_tuple_gives_an_unsafe_fix() {
    let source = format!(
        "class Shape:\n    pass\n\n\n{}",
        isinstance_chain(&["(int, Shape)", "str", "bytes"])
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_safe_class_at_a_later_position_of_a_tuple_in_a_later_arm_gives_an_unsafe_fix() {
    let source = format!(
        "class Shape:\n    pass\n\n\n{}",
        isinstance_chain(&["int", "(str, bytes, Shape)", "list"])
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn two_safe_classes_in_a_tuple_give_an_unsafe_fix() {
    let source = format!(
        "class Shape:\n    pass\n\n\nclass Point:\n    pass\n\n\n{}",
        isinstance_chain(&["(Shape, Point)", "str", "bytes"])
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn builtins_anywhere_in_a_tuple_keep_the_fix_safe() {
    let source = isinstance_chain(&["(int, str, bytes, float)", "(list, dict)", "(set, tuple)"]);
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn a_safe_class_in_an_or_operand_after_the_first_keeps_the_fix_safe() {
    let source = format!(
        "class Shape:\n    pass\n\n\n{}",
        chain(&[
            "isinstance(x, int) or isinstance(x, Shape)",
            "isinstance(x, str)",
            "isinstance(x, bytes)",
        ])
    );
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn a_safe_class_after_the_first_position_of_a_tuple_inside_an_or_gives_an_unsafe_fix() {
    let source = format!(
        "class Shape:\n    pass\n\n\n{}",
        chain(&[
            "isinstance(x, int) or isinstance(x, (str, Shape))",
            "isinstance(x, bytes)",
            "isinstance(x, list)",
        ])
    );
    assert_applicability(&source, Applicability::Unsafe);
}

// Applicability: unsafe names

#[test]
fn a_module_constant_holding_a_tuple_gives_an_unsafe_fix() {
    let source = format!(
        "NUMBERS = (int, float)\n\n\n{}",
        isinstance_chain(&["NUMBERS", "str", "bytes"])
    );
    let expected = text(
        r#"
NUMBERS = (int, float)


match x:
    case NUMBERS():
        pass
    case str():
        pass
    case bytes():
        pass
"#,
    );
    assert_unsafe_rewrite(&source, &expected);
}

#[test]
fn an_alias_of_a_union_gives_an_unsafe_fix() {
    let source = format!(
        "IntOrStr = int | str\n\n\n{}",
        isinstance_chain(&["IntOrStr", "float", "bytes"])
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn an_imported_name_gives_an_unsafe_fix() {
    for import in [
        "from numbers import Number\n",
        "from numbers import Real as Number\n",
    ] {
        let source = format!(
            "{import}\n\n{}",
            isinstance_chain(&["Number", "str", "bytes"])
        );
        assert_applicability(&source, Applicability::Unsafe);
    }
}

#[test]
fn a_name_bound_nowhere_that_is_not_a_listed_builtin_gives_an_unsafe_fix() {
    for class in [
        "Missing",
        "Exception",
        "ValueError",
        "Ellipsis",
        "BaseException",
    ] {
        let source = isinstance_chain(&[class, "str", "bytes"]);
        assert_applicability(&source, Applicability::Unsafe);
    }
}

#[test]
fn a_dotted_name_gives_an_unsafe_fix() {
    let source = text(
        r#"
if isinstance(x, numbers.Number):
    a()
elif isinstance(x, str):
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case numbers.Number():
        a()
    case str():
        b()
    case _:
        c()
"#,
    );
    assert_unsafe_rewrite(&source, &expected);
}

#[test]
fn a_deeply_dotted_name_gives_an_unsafe_fix() {
    let source = isinstance_chain(&["collections.abc.Mapping", "str", "bytes"]);
    assert_applicability(&source, Applicability::Unsafe);
    let source = isinstance_chain(&["(str, collections.abc.Mapping)", "bytes", "list"]);
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_dotted_name_in_an_or_gives_an_unsafe_fix() {
    let source = chain(&[
        "isinstance(x, int) or isinstance(x, numbers.Number)",
        "isinstance(x, str)",
        "isinstance(x, bytes)",
    ]);
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_dotted_name_whose_root_is_a_safe_class_is_still_unsafe() {
    let source = format!(
        "class Shape:\n    pass\n\n\n{}",
        isinstance_chain(&["Shape.Inner", "str", "bytes"])
    );
    assert_applicability(&source, Applicability::Unsafe);
}

// Applicability: the weakest wins

#[test]
fn a_safe_and_an_unsafe_class_give_an_unsafe_fix() {
    let source = isinstance_chain(&["int", "numbers.Number", "str"]);
    assert_applicability(&source, Applicability::Unsafe);
    let source = isinstance_chain(&["numbers.Number", "int", "str"]);
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn an_unsafe_name_in_a_later_arm_makes_the_whole_chain_unsafe() {
    let source = isinstance_chain(&["int", "str", "bytes", "list", "float", "numbers.Number"]);
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_bound_isinstance_beats_an_unsafe_class() {
    let source = format!(
        "isinstance = print\n{}",
        isinstance_chain(&["int", "numbers.Number", "str"])
    );
    assert_applicability(&source, Applicability::DisplayOnly);
}

#[test]
fn a_line_continuation_beats_a_safe_class() {
    let source = text(
        r#"
if isinstance(x, int):
    total = 1 + \
        2
elif isinstance(x, str):
    b()
else:
    c()
"#,
    );
    assert_applicability(&source, Applicability::DisplayOnly);
}

#[test]
fn a_line_continuation_beats_an_unsafe_class() {
    let source = text(
        r#"
if isinstance(x, numbers.Number):
    total = 1 + \
        2
elif isinstance(x, str):
    b()
else:
    c()
"#,
    );
    assert_applicability(&source, Applicability::DisplayOnly);
}

#[test]
fn safe_unsafe_and_display_only_causes_together_give_a_display_only_fix() {
    let source = text(
        r#"
isinstance = print
if isinstance(x, int):
    a()
elif isinstance(x, numbers.Number):
    b()
elif isinstance(x, str): c()
"#,
    );
    assert_applicability(&source, Applicability::DisplayOnly);
}

#[test]
fn no_fix_beats_every_other_kind() {
    let source = text(
        r#"
isinstance = print
if (isinstance(x, numbers.Number)  # a comment
        or isinstance(x, int)):
    a()
elif isinstance(x, str): b()
else:
    c()
"#,
    );
    assert_reported_without_a_fix(&source);
}

// Fixes that are display-only or absent because of the text

#[test]
fn a_body_on_the_header_line_gets_a_display_only_rewrite() {
    let source = text(
        r#"
if isinstance(x, int): a()
elif isinstance(x, str): b()
else: c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int(): a()
    case str(): b()
    case _: c()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn one_arm_with_its_body_on_the_header_line_makes_the_rewrite_display_only() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str): b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        a()
    case str(): b()
    case _:
        c()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_backslash_line_continuation_in_a_body_gets_a_display_only_rewrite() {
    let source = text(
        r#"
if isinstance(x, int):
    total = 1 + \
        2
elif isinstance(x, str):
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        total = 1 + \
            2
    case str():
        b()
    case _:
        c()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_comment_between_a_keyword_and_its_colon_gets_no_fix() {
    let in_the_if = text(
        r#"
if (isinstance(x, int)  # int
        or isinstance(x, float)):
    a()
elif isinstance(x, str):
    b()
else:
    c()
"#,
    );
    assert_reported_without_a_fix(&in_the_if);
    let in_an_elif = text(
        r#"
if isinstance(x, int):
    a()
elif (  # why str
    isinstance(x, str)
):
    b()
else:
    c()
"#,
    );
    assert_reported_without_a_fix(&in_an_elif);
    let in_the_else = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
else:  # anything else
    c()
"#,
    );
    assert_safe_rewrite(
        &in_the_else,
        &text(
            r#"
match x:
    case int():
        a()
    case str():
        b()
    case _:  # anything else
        c()
"#,
        ),
    );
}

#[test]
fn a_multi_line_string_in_a_body_gets_no_fix() {
    let source = text(
        r#"
if isinstance(x, int):
    text = """first
    second"""
elif isinstance(x, str):
    b()
else:
    c()
"#,
    );
    assert_reported_without_a_fix(&source);
}

#[test]
fn a_multi_line_string_in_a_later_arm_gets_no_fix() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
else:
    text = """first
    second"""
"#,
    );
    assert_reported_without_a_fix(&source);
}

#[test]
fn a_form_feed_in_the_indentation_of_a_body_line_gets_no_fix() {
    let source = "\
if isinstance(x, int):
    a()
\x0c    b()
elif isinstance(x, str):
    c()
else:
    d()
";
    assert_reported_without_a_fix(source);
}

#[test]
fn a_bracket_continuation_at_column_zero_gets_no_fix() {
    let source = text(
        r#"
def f(x):
    if isinstance(x, int):
        return [
"a",
        ]
    elif isinstance(x, str):
        return 2
    else:
        return 3
"#,
    );
    assert_reported_without_a_fix(&source);
}

// fix_source: which fixes are applied

fn unsafe_chain_source() -> String {
    text(
        r#"
def f(x):
    if isinstance(x, numbers.Number):
        return 1
    elif isinstance(x, str):
        return 2
    else:
        return 3
"#,
    )
}

fn unsafe_chain_fixed() -> String {
    text(
        r#"
def f(x):
    match x:
        case numbers.Number():
            return 1
        case str():
            return 2
        case _:
            return 3
"#,
    )
}

#[test]
fn a_safe_fix_is_applied_without_unsafe_fixes() {
    let source = isinstance_chain(&["int", "str", "float"]);
    let result = fixed(&source, false);
    assert_eq!(result.fixed, 1);
    assert_eq!(result.introduced_syntax_error, None);
    assert!(result.source.starts_with("match x:\n"));
    assert!(
        result.diagnostics.is_empty(),
        "got {:?}",
        result.diagnostics
    );
}

#[test]
fn an_unsafe_chain_is_left_alone_without_unsafe_fixes() {
    let source = unsafe_chain_source();
    let result = fixed(&source, false);
    assert_eq!(result.fixed, 0);
    assert_eq!(result.source, source);
    let remaining: Vec<&Diagnostic> = result.diagnostics.iter().filter(|d| is_knr002(d)).collect();
    assert_eq!(remaining.len(), 1, "got {remaining:?}");
    assert_eq!(
        remaining[0].fix.as_ref().map(|fix| fix.applicability()),
        Some(Applicability::Unsafe)
    );
}

#[test]
fn an_unsafe_chain_is_converted_with_unsafe_fixes() {
    let source = unsafe_chain_source();
    let result = fixed(&source, true);
    assert_eq!(result.fixed, 1);
    assert_eq!(result.introduced_syntax_error, None);
    assert_eq!(result.source, unsafe_chain_fixed());
    assert!(
        result.diagnostics.is_empty(),
        "got {:?}",
        result.diagnostics
    );
}

#[test]
fn an_unsafe_chain_converted_with_unsafe_fixes_is_stable() {
    let first = fixed(&unsafe_chain_source(), true);
    assert_eq!(first.fixed, 1);
    let second = fixed(&first.source, true);
    assert_eq!(second.fixed, 0);
    assert_eq!(second.source, first.source);
}

#[test]
fn a_display_only_chain_is_never_applied() {
    let source = format!("isinstance = print\n{CHAIN}");
    for unsafe_fixes in [false, true] {
        let result = fixed(&source, unsafe_fixes);
        assert_eq!(result.fixed, 0, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(result.source, source, "unsafe_fixes {unsafe_fixes}");
        let remaining: Vec<&Diagnostic> =
            result.diagnostics.iter().filter(|d| is_knr002(d)).collect();
        assert_eq!(remaining.len(), 1, "got {remaining:?}");
        assert_eq!(
            remaining[0].fix.as_ref().map(|fix| fix.applicability()),
            Some(Applicability::DisplayOnly)
        );
    }
}

#[test]
fn a_chain_without_a_fix_is_left_alone() {
    let source = text(
        r#"
if isinstance(x, int):
    text = """first
    second"""
elif isinstance(x, str):
    b()
else:
    c()
"#,
    );
    assert_reported_without_a_fix(&source);
    for unsafe_fixes in [false, true] {
        let result = fixed(&source, unsafe_fixes);
        assert_eq!(result.fixed, 0);
        assert_eq!(result.source, source);
    }
}

#[test]
fn a_file_with_a_safe_and_an_unsafe_chain_applies_only_the_safe_one_by_default() {
    let source = format!(
        "{}\n\n{}",
        unsafe_chain_source().trim_end(),
        text(
            r#"
def g(x):
    if isinstance(x, int):
        return 1
    elif isinstance(x, bytes):
        return 2
    else:
        return 3
"#,
        )
    );
    let safe_only = fixed(&source, false);
    assert_eq!(safe_only.fixed, 1);
    assert!(safe_only.source.contains("isinstance(x, numbers.Number)"));
    assert!(safe_only.source.contains("case bytes():"));
    let both = fixed(&source, true);
    assert_eq!(both.fixed, 2);
    assert!(both.source.contains("case numbers.Number():"));
    assert!(!both.source.contains("isinstance"));
}

// Nested chains of KNR001 and KNR002

#[test]
fn a_knr002_chain_in_a_knr001_arm_is_converted_and_stable() {
    let source = text(
        r#"
def f(status, kind):
    if status == 1:
        if isinstance(kind, int):
            return "a"
        elif isinstance(kind, str):
            return "b"
        else:
            return "c"
    elif status == 2:
        return "two"
    else:
        return "other"
"#,
    );
    let expected = text(
        r#"
def f(status, kind):
    match status:
        case 1:
            match kind:
                case int():
                    return "a"
                case str():
                    return "b"
                case _:
                    return "c"
        case 2:
            return "two"
        case _:
            return "other"
"#,
    );
    let diagnostics = lint(&source);
    assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
    for unsafe_fixes in [false, true] {
        let result = fixed(&source, unsafe_fixes);
        assert_eq!(result.introduced_syntax_error, None);
        assert_eq!(result.source, expected, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(result.fixed, 2);
        assert!(
            result.diagnostics.is_empty(),
            "got {:?}",
            result.diagnostics
        );
        let again = fixed(&result.source, unsafe_fixes);
        assert_eq!(again.fixed, 0);
        assert_eq!(again.source, result.source);
    }
}

#[test]
fn a_knr001_chain_in_a_knr002_arm_is_converted_and_stable() {
    let source = text(
        r#"
def f(value, status):
    if isinstance(value, int):
        if status == 1:
            return "a"
        elif status == 2:
            return "b"
        else:
            return "c"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"
"#,
    );
    let expected = text(
        r#"
def f(value, status):
    match value:
        case int():
            match status:
                case 1:
                    return "a"
                case 2:
                    return "b"
                case _:
                    return "c"
        case str():
            return "str"
        case _:
            return "other"
"#,
    );
    let diagnostics = lint(&source);
    assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
    for unsafe_fixes in [false, true] {
        let result = fixed(&source, unsafe_fixes);
        assert_eq!(result.introduced_syntax_error, None);
        assert_eq!(result.source, expected, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(result.fixed, 2);
        assert!(
            result.diagnostics.is_empty(),
            "got {:?}",
            result.diagnostics
        );
        let again = fixed(&result.source, unsafe_fixes);
        assert_eq!(again.fixed, 0);
        assert_eq!(again.source, result.source);
    }
}

#[test]
fn a_knr002_chain_in_a_knr002_arm_is_converted_and_stable() {
    let source = text(
        r#"
def f(value, other):
    if isinstance(value, int):
        if isinstance(other, int):
            return "a"
        elif isinstance(other, str):
            return "b"
        else:
            return "c"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"
"#,
    );
    let result = fixed(&source, false);
    assert_eq!(result.fixed, 2);
    assert_eq!(result.introduced_syntax_error, None);
    assert!(!result.source.contains("isinstance"));
    assert_parses(&result.source);
    let again = fixed(&result.source, false);
    assert_eq!(again.fixed, 0);
    assert_eq!(again.source, result.source);
}

#[test]
fn an_unsafe_knr002_chain_in_a_knr001_arm_needs_unsafe_fixes() {
    let source = text(
        r#"
def f(status, kind):
    if status == 1:
        if isinstance(kind, numbers.Number):
            return "a"
        elif isinstance(kind, str):
            return "b"
        else:
            return "c"
    elif status == 2:
        return "two"
    else:
        return "other"
"#,
    );
    let safe_only = fixed(&source, false);
    assert_eq!(safe_only.fixed, 1);
    assert!(safe_only.source.contains("match status:"));
    assert!(
        safe_only
            .source
            .contains("if isinstance(kind, numbers.Number):")
    );
    let both = fixed(&source, true);
    assert_eq!(both.fixed, 2);
    assert!(both.source.contains("case numbers.Number():"));
    assert!(!both.source.contains("isinstance"));
    let again = fixed(&both.source, true);
    assert_eq!(again.fixed, 0);
    assert_eq!(again.source, both.source);
}

// The fixture

fn applicability_label(diagnostic: &Diagnostic) -> &'static str {
    match diagnostic.fix.as_ref().map(|fix| fix.applicability()) {
        Some(Applicability::Safe) => "safe",
        Some(Applicability::Unsafe) => "unsafe",
        Some(Applicability::DisplayOnly) => "display-only",
        None => "no-fix",
    }
}

fn render(source: &str, diagnostics: &[Diagnostic]) -> String {
    let map = SourceMap::new(source);
    diagnostics
        .iter()
        .map(|diagnostic| {
            let start = map.location(diagnostic.range.start());
            let end = map.location(diagnostic.range.end());
            let code = diagnostic
                .kind
                .code()
                .expect("the fixture has no syntax errors");
            format!(
                "{}:{}-{}:{} {} {} {}\n",
                start.row,
                start.column,
                end.row,
                end.column,
                code,
                applicability_label(diagnostic),
                diagnostic.message
            )
        })
        .collect()
}

#[test]
fn the_fixture_diagnostics_match_the_snapshot() {
    let diagnostics = lint(FIXTURE);
    assert_snapshot!(render(FIXTURE, &diagnostics));
}

#[test]
fn the_fixture_has_no_syntax_errors_and_only_knr002_diagnostics() {
    let diagnostics = lint(FIXTURE);
    assert!(!diagnostics.is_empty());
    assert!(diagnostics.iter().all(is_knr002), "got {diagnostics:?}");
}

#[test]
fn the_fixture_reports_exactly_the_chains_marked_expect() {
    let expected: BTreeSet<usize> = FIXTURE
        .lines()
        .enumerate()
        .filter(|(_, line)| line.trim() == "# expect: KNR002")
        .map(|(index, _)| index + 2)
        .collect();
    assert!(!expected.is_empty());
    let map = SourceMap::new(FIXTURE);
    let diagnostics = lint(FIXTURE);
    let reported: BTreeSet<usize> = diagnostics
        .iter()
        .map(|d| map.location(d.range.start()).row)
        .collect();
    assert_eq!(
        reported.len(),
        diagnostics.len(),
        "a chain is reported once"
    );
    assert_eq!(reported, expected);
}

#[test]
fn every_fixture_marker_sits_directly_above_an_if() {
    let lines: Vec<&str> = FIXTURE.lines().collect();
    let mut markers = 0;
    for (index, line) in lines.iter().enumerate() {
        let line = line.trim();
        if line == "# expect: KNR002" || line.starts_with("# ok:") {
            markers += 1;
            let next = lines.get(index + 1).map(|next| next.trim());
            assert!(
                next.is_some_and(|next| next.starts_with("if ")),
                "line {}: the marker is not directly above an `if`",
                index + 1
            );
        }
    }
    assert!(markers > 0);
}

#[test]
fn the_fixture_has_expected_and_unreported_cases() {
    let expect = FIXTURE
        .lines()
        .filter(|line| line.trim() == "# expect: KNR002")
        .count();
    let ok = FIXTURE
        .lines()
        .filter(|line| line.trim().starts_with("# ok:"))
        .count();
    assert!(expect >= 25, "{expect} reported cases");
    assert!(ok >= 25, "{ok} unreported cases");
}

#[test]
fn the_fixture_holds_safe_unsafe_display_only_and_no_fix_diagnostics() {
    let diagnostics = lint(FIXTURE);
    let applicabilities: Vec<Option<Applicability>> = diagnostics
        .iter()
        .map(|d| d.fix.as_ref().map(|fix| fix.applicability()))
        .collect();
    for expected in [
        Some(Applicability::Safe),
        Some(Applicability::Unsafe),
        Some(Applicability::DisplayOnly),
        None,
    ] {
        assert!(
            applicabilities.contains(&expected),
            "the fixture holds no diagnostic with the fix {expected:?}"
        );
    }
    assert!(
        diagnostics
            .iter()
            .filter_map(|d| d.fix.as_ref())
            .all(|fix| fix.message() == Some(FIX_MESSAGE))
    );
}

#[test]
fn the_fixture_binds_no_isinstance_and_has_no_star_import() {
    assert!(!FIXTURE.contains("isinstance ="));
    assert!(!FIXTURE.contains("def isinstance("));
    assert!(!FIXTURE.contains("import *"));
}

// The guards over the fixture: the fixed output re-parses, a second fix changes nothing, and
// the fix keeps what it must keep

fn top_level_def_names(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.strip_prefix("def "))
        .filter_map(|rest| rest.split('(').next())
        .collect()
}

fn has_fix_of(diagnostic: &Diagnostic, applicability: Applicability) -> bool {
    diagnostic
        .fix
        .iter()
        .any(|fix| fix.applicability() == applicability)
}

#[test]
fn the_fixture_parses() {
    assert!(parse_module(FIXTURE).is_ok());
}

#[test]
fn the_fixed_fixtures_parse() {
    for unsafe_fixes in [false, true] {
        let result = fixed(FIXTURE, unsafe_fixes);
        assert!(result.fixed > 0, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(result.introduced_syntax_error, None);
        if let Err(error) = parse_module(&result.source) {
            panic!("the fixed fixture (unsafe_fixes {unsafe_fixes}) does not parse: {error}");
        }
    }
}

#[test]
fn fixing_the_fixed_fixtures_changes_nothing() {
    for unsafe_fixes in [false, true] {
        let first = fixed(FIXTURE, unsafe_fixes);
        assert!(first.fixed > 0, "unsafe_fixes {unsafe_fixes}");

        let second = fixed(&first.source, unsafe_fixes);

        assert_eq!(second.fixed, 0, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(second.source, first.source, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(second.introduced_syntax_error, None);
    }
}

#[test]
fn the_unsafe_run_fixes_more_than_the_safe_run() {
    let safe = fixed(FIXTURE, false);
    let both = fixed(FIXTURE, true);
    assert!(both.fixed > safe.fixed, "{} and {}", both.fixed, safe.fixed);
    assert_ne!(both.source, safe.source);
}

#[test]
fn every_top_level_function_is_still_there_in_the_same_order() {
    let before = top_level_def_names(FIXTURE);
    assert!(!before.is_empty());
    for unsafe_fixes in [false, true] {
        let result = fixed(FIXTURE, unsafe_fixes);
        assert!(result.fixed > 0, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(top_level_def_names(&result.source), before);
    }
}

#[test]
fn no_diagnostic_of_the_safe_run_has_a_safe_fix_and_the_unsafe_ones_remain() {
    let result = fixed(FIXTURE, false);

    let safe: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| has_fix_of(d, Applicability::Safe))
        .collect();
    assert!(safe.is_empty(), "safe fixes left: {safe:?}");
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| has_fix_of(d, Applicability::Unsafe)),
        "the unsafe chains are left in the safe-only run"
    );
}

#[test]
fn no_diagnostic_of_the_unsafe_run_has_a_safe_or_an_unsafe_fix() {
    let result = fixed(FIXTURE, true);

    let left: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| has_fix_of(d, Applicability::Safe) || has_fix_of(d, Applicability::Unsafe))
        .collect();
    assert!(left.is_empty(), "fixes left: {left:?}");
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| has_fix_of(d, Applicability::DisplayOnly)),
        "the display-only chains are never applied"
    );
}

#[test]
fn the_safe_fixed_fixture_matches_its_snapshot() {
    let result = fixed(FIXTURE, false);

    assert_snapshot!("knr002_fixture_fixed", result.source);
}

#[test]
fn the_unsafe_fixed_fixture_matches_its_snapshot() {
    let result = fixed(FIXTURE, true);

    assert_snapshot!("knr002_fixture_fixed_unsafe", result.source);
}

#[test]
fn a_fixture_with_crlf_line_endings_is_fixed_to_crlf_only() {
    let crlf = FIXTURE.replace('\n', "\r\n");

    for unsafe_fixes in [false, true] {
        let result = fixed(&crlf, unsafe_fixes);

        assert!(result.fixed > 0, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(result.introduced_syntax_error, None);
        assert!(
            !result.source.replace("\r\n", "").contains('\n'),
            "a bare line feed is left in the fixed output (unsafe_fixes {unsafe_fixes})"
        );
        assert!(result.source.contains("match value:\r\n"));
        if let Err(error) = parse_module(&result.source) {
            panic!("the fixed CRLF fixture does not parse: {error}");
        }
    }
}

// The minimum of branches (`min-branches`): this rule reads its own option

fn knr002_with_min_branches(min_branches: usize) -> LinterSettings {
    LinterSettings {
        rule_options: RuleOptions {
            isinstance_chain_to_match: ChainOptions { min_branches },
            ..RuleOptions::default()
        },
        ..LinterSettings::default()
    }
}

fn knr001_with_min_branches(min_branches: usize) -> LinterSettings {
    LinterSettings {
        rule_options: RuleOptions {
            if_chain_to_match: ChainOptions { min_branches },
            ..RuleOptions::default()
        },
        ..LinterSettings::default()
    }
}

fn lint_with(source: &str, settings: &LinterSettings) -> Vec<Diagnostic> {
    lint_source(Path::new("a.py"), source, settings)
}

fn fix_with_settings(source: &str, settings: &LinterSettings) -> FixResult {
    fix_source(Path::new("a.py"), source, settings, true)
}

const TWO_ARMS_ELIF: &str = "if isinstance(x, int):\n    a()\nelif isinstance(x, str):\n    b()\n";

const TWO_ARMS_ELSE: &str = "if isinstance(x, int):\n    a()\nelse:\n    b()\n";

#[test]
fn a_two_arm_chain_is_not_reported_by_default() {
    for source in [TWO_ARMS_ELIF, TWO_ARMS_ELSE] {
        let diagnostics = lint(source);
        assert!(diagnostics.is_empty(), "got {diagnostics:?} for:\n{source}");
    }
}

#[test]
fn a_two_arm_chain_is_reported_when_min_branches_is_two() {
    let settings = knr002_with_min_branches(2);
    for source in [TWO_ARMS_ELIF, TWO_ARMS_ELSE] {
        let diagnostics = lint_with(source, &settings);
        assert_eq!(diagnostics.len(), 1, "got {diagnostics:?} for:\n{source}");
        assert_eq!(
            diagnostics[0].kind,
            DiagnosticKind::Rule(Rule::IsinstanceChainToMatch.code())
        );
        assert_eq!(diagnostics[0].message, message("x"));
        assert_eq!(usize::from(diagnostics[0].range.start()), 0);
    }
}

#[test]
fn a_single_arm_is_not_reported_even_when_min_branches_is_two() {
    let settings = knr002_with_min_branches(2);
    let diagnostics = lint_with("if isinstance(x, int):\n    a()\n", &settings);
    assert!(diagnostics.is_empty(), "got {diagnostics:?}");
}

#[test]
fn a_three_arm_chain_is_still_reported_when_min_branches_is_two() {
    let source = isinstance_chain(&["int", "str", "float"]);
    assert_eq!(lint_with(&source, &knr002_with_min_branches(2)).len(), 1);
}

#[test]
fn min_branches_four_silences_a_three_arm_chain() {
    let settings = knr002_with_min_branches(4);
    let three = isinstance_chain(&["int", "str", "float"]);
    assert_eq!(lint(&three).len(), 1, "the default reports it");
    assert!(lint_with(&three, &settings).is_empty());
    let two_and_else =
        "if isinstance(x, int):\n    a()\nelif isinstance(x, str):\n    b()\nelse:\n    c()\n";
    assert!(lint_with(two_and_else, &settings).is_empty());
}

#[test]
fn min_branches_four_reports_a_four_arm_chain() {
    let settings = knr002_with_min_branches(4);
    let four = isinstance_chain(&["int", "str", "float", "bytes"]);
    assert_eq!(lint_with(&four, &settings).len(), 1);
    let three_and_else = format!(
        "{}else:\n    pass\n",
        isinstance_chain(&["int", "str", "float"])
    );
    assert_eq!(lint_with(&three_and_else, &settings).len(), 1);
}

#[test]
fn the_equality_rule_option_does_not_make_this_rule_report_a_two_arm_chain() {
    let settings = knr001_with_min_branches(2);
    for source in [TWO_ARMS_ELIF, TWO_ARMS_ELSE] {
        let diagnostics = lint_with(source, &settings);
        assert!(diagnostics.is_empty(), "got {diagnostics:?} for:\n{source}");
    }
}

#[test]
fn the_equality_rule_option_does_not_silence_this_rule() {
    let three = isinstance_chain(&["int", "str", "float"]);
    assert_eq!(lint_with(&three, &knr001_with_min_branches(4)).len(), 1);
}

#[test]
fn this_rules_option_does_not_apply_to_the_other_rule() {
    let source =
        format!("{TWO_ARMS_ELIF}if status == 1:\n    one()\nelif status == 2:\n    two()\n");
    let diagnostics = lint_with(&source, &knr002_with_min_branches(2));
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].kind,
        DiagnosticKind::Rule(Rule::IsinstanceChainToMatch.code())
    );
}

#[test]
fn a_two_arm_chain_with_an_elif_becomes_a_match() {
    let settings = knr002_with_min_branches(2);
    let result = fix_with_settings(TWO_ARMS_ELIF, &settings);
    assert_eq!(result.fixed, 1);
    assert_eq!(result.introduced_syntax_error, None);
    assert_eq!(
        result.source,
        "match x:\n    case int():\n        a()\n    case str():\n        b()\n"
    );
    assert_parses(&result.source);
    let again = fix_with_settings(&result.source, &settings);
    assert_eq!(again.fixed, 0);
    assert_eq!(again.source, result.source);
}

#[test]
fn a_two_arm_chain_with_an_else_becomes_a_match_with_a_wildcard() {
    let settings = knr002_with_min_branches(2);
    let result = fix_with_settings(TWO_ARMS_ELSE, &settings);
    assert_eq!(result.fixed, 1);
    assert_eq!(result.introduced_syntax_error, None);
    assert_eq!(
        result.source,
        "match x:\n    case int():\n        a()\n    case _:\n        b()\n"
    );
    assert_parses(&result.source);
    let again = fix_with_settings(&result.source, &settings);
    assert_eq!(again.fixed, 0);
    assert_eq!(again.source, result.source);
}

#[test]
fn a_two_arm_chain_is_left_alone_by_the_fix_with_the_default_minimum() {
    for source in [TWO_ARMS_ELIF, TWO_ARMS_ELSE] {
        let result = fix_with_settings(source, &LinterSettings::default());
        assert_eq!(result.fixed, 0);
        assert_eq!(result.source, source);
    }
}

// Partial chains: the first arms are `isinstance` arms, a later arm is not. The first k arms
// become `case C():` arms and the rest of the chain goes under `case _:`, when k >= 1 and
// k + 1 >= min-branches.

/// Two builtin `isinstance` arms, then a comparison arm with its own `else`.
const PARTIAL: &str = "\
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
else:
    d()
";

const PARTIAL_MATCH: &str = "\
match x:
    case int():
        a()
    case str():
        b()
    case _:
        if x is None:
            c()
        else:
            d()
";

/// Two builtin `isinstance` arms, a comparison arm, then a check of `float` in the rest.
const PARTIAL_CLASSES: &str = "\
if isinstance(x, int):
    pass
elif isinstance(x, str):
    pass
elif x is None:
    pass
elif isinstance(x, float):
    pass
";

const PARTIAL_CLASSES_MATCH: &str = "\
match x:
    case int():
        pass
    case str():
        pass
    case _:
        if x is None:
            pass
        elif isinstance(x, float):
            pass
";

/// The same chain with a dotted class in the prefix.
const PARTIAL_UNSAFE: &str = "\
if isinstance(x, numbers.Number):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
";

const PARTIAL_UNSAFE_MATCH: &str = "\
match x:
    case numbers.Number():
        a()
    case str():
        b()
    case _:
        if x is None:
            c()
";

// Diagnostics: message, range, how often

#[test]
fn a_partial_chain_is_a_knr002_diagnostic_of_the_registered_rule_with_the_same_message() {
    let rule = Rule::from_code(CODE).expect("KNR002 is registered");
    let diagnostics = lint(PARTIAL);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::Rule(rule.code()));
    assert_eq!(
        diagnostics[0].message,
        "Convert `isinstance` chain on `x` to `match`"
    );
}

#[test]
fn the_message_of_a_partial_chain_names_an_attribute_subject() {
    let source = text(
        r#"
if isinstance(self.kind, int):
    pass
elif isinstance(self.kind, str):
    pass
elif self.kind is None:
    pass
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    assert_eq!(diagnostic.message, message("self.kind"));
}

#[test]
fn the_range_of_a_partial_chain_is_the_first_header_from_the_if_keyword_through_the_colon() {
    let source = text(
        r#"
def f(value):
    if isinstance(value, int):
        return 1
    elif isinstance(value, str):
        return 2
    elif value is None:
        return 3
    else:
        return 4
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    let map = SourceMap::new(&source);
    let start = map.location(diagnostic.range.start());
    let end = map.location(diagnostic.range.end());
    assert_eq!((start.row, start.column), (2, 5));
    assert_eq!((end.row, end.column), (2, 31));
}

#[test]
fn a_partial_chain_with_a_long_rest_is_reported_once() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
elif isinstance(x, float):
    d()
elif isinstance(x, bytes):
    e()
elif x:
    f()
else:
    g()
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(usize::from(diagnostics[0].range.start()), 0);
}

#[test]
fn a_partial_chain_nested_in_a_prefix_arm_and_the_outer_chain_are_both_reported() {
    let source = text(
        r#"
if isinstance(x, int):
    if isinstance(y, int):
        pass
    elif isinstance(y, str):
        pass
    elif y is None:
        pass
elif isinstance(x, str):
    pass
elif x is None:
    pass
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
    assert_eq!(diagnostics[0].message, message("x"));
    assert_eq!(diagnostics[1].message, message("y"));
}

// The arms that end the prefix: anything that is not a supported `isinstance` arm

#[test]
fn every_arm_that_is_not_a_supported_isinstance_arm_ends_the_prefix() {
    for condition in [
        "not isinstance(x, float)",
        "isinstance(x, float) and x",
        "x and isinstance(x, float)",
        "isinstance(x, float) or x",
        "isinstance(x, float) or not isinstance(x, bytes)",
        "isinstance(x, classinfo=float)",
        "isinstance(x)",
        "isinstance(x, float, bytes)",
        "isinstance(*args)",
        "isinstance(x, bytes | str)",
        "isinstance(x, type(None))",
        "isinstance(x, (float, (list, dict)))",
        "isinstance(x, ())",
        "builtins.isinstance(x, float)",
        "isinstance(y, float)",
        "isinstance(x.kind, float)",
        "x is None",
        "x == \"a\"",
        "x in (\"a\", \"b\")",
        "x",
    ] {
        let source = format!(
            "if isinstance(x, int):\n    a()\nelif isinstance(x, (str, bytes)):\n    b()\nelif isinstance(x, float) or isinstance(x, complex):\n    c()\nelif {condition}:\n    d()\nelif isinstance(x, list):\n    e()\nelse:\n    f()\n"
        );
        let expected = format!(
            "match x:\n    case int():\n        a()\n    case str() | bytes():\n        b()\n    case float() | complex():\n        c()\n    case _:\n        if {condition}:\n            d()\n        elif isinstance(x, list):\n            e()\n        else:\n            f()\n"
        );
        assert_safe_rewrite(&source, &expected);
    }
}

#[test]
fn the_prefix_ends_at_the_first_arm_that_is_not_supported_even_when_later_arms_are() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
elif isinstance(x, float):
    d()
elif isinstance(x, bytes):
    e()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        a()
    case str():
        b()
    case _:
        if x is None:
            c()
        elif isinstance(x, float):
            d()
        elif isinstance(x, bytes):
            e()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_comparison_arm_after_two_isinstance_arms_is_reported_by_this_rule_alone() {
    for condition in ["x is None", "x == \"a\""] {
        let source = chain(&["isinstance(x, int)", "isinstance(x, str)", condition]);
        let diagnostics = lint(&source);
        assert_eq!(diagnostics.len(), 1, "got {diagnostics:?} for:\n{source}");
        assert!(is_knr002(&diagnostics[0]), "got {diagnostics:?}");
    }
}

// Fallback: no qualifying prefix, today's behaviour

#[test]
fn a_prefix_of_one_arm_is_not_reported_by_default() {
    assert_not_reported(&chain(&["isinstance(x, int)", "x is None"]));
    assert_not_reported(&chain(&[
        "isinstance(x, int)",
        "x is None",
        "isinstance(x, str)",
    ]));
    assert_not_reported(&chain(&[
        "isinstance(x, int)",
        "x is None",
        "isinstance(x, str)",
        "isinstance(x, float)",
    ]));
    assert_not_reported(&format!(
        "{}else:\n    pass\n",
        chain(&["isinstance(x, int)", "x is None"])
    ));
}

#[test]
fn a_chain_that_starts_with_an_arm_that_is_not_supported_is_not_reported() {
    assert_not_reported(&chain(&[
        "x is None",
        "isinstance(x, int)",
        "isinstance(x, str)",
        "isinstance(x, float)",
    ]));
    assert_not_reported(&chain(&[
        "not isinstance(x, int)",
        "isinstance(x, str)",
        "isinstance(x, float)",
    ]));
    assert_not_reported(&chain(&[
        "isinstance(x, int) and x",
        "isinstance(x, str)",
        "isinstance(x, float)",
    ]));
}

#[test]
fn a_partial_chain_is_not_reported_below_3_10_nor_fixed() {
    let settings = LinterSettings {
        target_version: PythonVersion::PY39,
        ..LinterSettings::default()
    };
    assert_eq!(lint(PARTIAL).len(), 1, "the default target reports it");
    let diagnostics = lint_source(Path::new("a.py"), PARTIAL, &settings);
    assert!(diagnostics.is_empty(), "got {diagnostics:?}");
    let result = fix_source(Path::new("a.py"), PARTIAL, &settings, true);
    assert_eq!(result.fixed, 0);
    assert_eq!(result.source, PARTIAL);
}

#[test]
fn a_partial_chain_is_reported_from_3_10() {
    for version in [PythonVersion::PY310, PythonVersion::PY312] {
        let settings = LinterSettings {
            target_version: version,
            ..LinterSettings::default()
        };
        let diagnostics = lint_source(Path::new("a.py"), PARTIAL, &settings);
        assert_eq!(diagnostics.len(), 1, "{version:?}");
    }
}

// The minimum of branches counts the prefix and the `case _:`

#[test]
fn with_min_branches_two_a_prefix_of_one_arm_is_enough() {
    let settings = knr002_with_min_branches(2);
    let source = "if isinstance(x, int):\n    a()\nelif x is None:\n    b()\n";
    let diagnostics = lint_with(source, &settings);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(diagnostics[0].message, message("x"));
    assert_eq!(usize::from(diagnostics[0].range.start()), 0);
    let result = fix_with_settings(source, &settings);
    assert_eq!(result.fixed, 1);
    assert_eq!(result.introduced_syntax_error, None);
    assert_eq!(
        result.source,
        "match x:\n    case int():\n        a()\n    case _:\n        if x is None:\n            b()\n"
    );
    assert_parses(&result.source);
    let again = fix_with_settings(&result.source, &settings);
    assert_eq!(again.fixed, 0);
    assert_eq!(again.source, result.source);
}

#[test]
fn with_min_branches_two_a_prefix_of_one_arm_and_a_longer_rest_is_reported() {
    let settings = knr002_with_min_branches(2);
    let source = "if isinstance(x, int):\n    a()\nelif x is None:\n    b()\nelif x:\n    c()\nelse:\n    d()\n";
    let result = fix_with_settings(source, &settings);
    assert_eq!(result.fixed, 1);
    assert_eq!(
        result.source,
        "match x:\n    case int():\n        a()\n    case _:\n        if x is None:\n            b()\n        elif x:\n            c()\n        else:\n            d()\n"
    );
}

#[test]
fn with_min_branches_two_a_chain_without_a_prefix_is_not_reported() {
    let settings = knr002_with_min_branches(2);
    let source = "if x is None:\n    a()\nelif isinstance(x, int):\n    b()\n";
    assert!(lint_with(source, &settings).is_empty());
    let source = "if not isinstance(x, int):\n    a()\nelif isinstance(x, str):\n    b()\n";
    assert!(lint_with(source, &settings).is_empty());
}

#[test]
fn with_min_branches_four_a_prefix_of_two_arms_is_not_enough() {
    let settings = knr002_with_min_branches(4);
    for conditions in [
        &["isinstance(x, int)", "isinstance(x, str)", "x is None"][..],
        &[
            "isinstance(x, int)",
            "isinstance(x, str)",
            "x is None",
            "isinstance(x, float)",
        ][..],
        &[
            "isinstance(x, int)",
            "isinstance(x, str)",
            "x is None",
            "isinstance(x, float)",
            "isinstance(x, bytes)",
        ][..],
    ] {
        let source = chain(conditions);
        assert!(
            lint_with(&source, &settings).is_empty(),
            "not reported for:\n{source}"
        );
    }
    let with_else = format!(
        "{}else:\n    pass\n",
        chain(&["isinstance(x, int)", "isinstance(x, str)", "x is None"])
    );
    assert!(lint_with(&with_else, &settings).is_empty());
}

#[test]
fn with_min_branches_four_a_prefix_of_three_arms_is_enough() {
    let settings = knr002_with_min_branches(4);
    let source = chain(&[
        "isinstance(x, int)",
        "isinstance(x, str)",
        "isinstance(x, float)",
        "x is None",
    ]);
    let diagnostics = lint_with(&source, &settings);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(usize::from(diagnostics[0].range.start()), 0);
    let result = fix_with_settings(&source, &settings);
    assert_eq!(result.fixed, 1);
    assert_eq!(
        result.source,
        "match x:\n    case int():\n        pass\n    case str():\n        pass\n    case float():\n        pass\n    case _:\n        if x is None:\n            pass\n"
    );
}

#[test]
fn with_min_branches_four_a_prefix_of_three_arms_and_a_longer_rest_is_reported() {
    let settings = knr002_with_min_branches(4);
    let source = "if isinstance(x, int):\n    a()\nelif isinstance(x, str):\n    b()\nelif isinstance(x, float):\n    c()\nelif x is None:\n    d()\nelse:\n    e()\n";
    assert_eq!(lint_with(source, &settings).len(), 1);
}

#[test]
fn the_equality_rule_option_does_not_change_whether_a_partial_chain_is_reported() {
    let two = "if isinstance(x, int):\n    a()\nelif x is None:\n    b()\n";
    assert!(lint_with(two, &knr001_with_min_branches(2)).is_empty());
    assert_eq!(lint_with(PARTIAL, &knr001_with_min_branches(4)).len(), 1);
}

// The fix (check 2): the exact text

#[test]
fn the_prefix_becomes_class_patterns_and_the_rest_goes_under_a_wildcard() {
    assert_safe_rewrite(PARTIAL, PARTIAL_MATCH);
}

#[test]
fn a_rest_without_an_else_is_one_if() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        a()
    case str():
        b()
    case _:
        if x is None:
            c()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn only_the_first_elif_of_the_rest_becomes_an_if() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
elif x:
    d()
elif isinstance(x, float):
    e()
else:
    f()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        a()
    case str():
        b()
    case _:
        if x is None:
            c()
        elif x:
            d()
        elif isinstance(x, float):
            e()
        else:
            f()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn tuples_and_ors_in_the_prefix_become_alternatives() {
    let source = text(
        r#"
if isinstance(x, (int, float)):
    a()
elif isinstance(x, str) or isinstance(x, (bytes, bytearray)):
    b()
elif x is None:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case int() | float():
        a()
    case str() | bytes() | bytearray():
        b()
    case _:
        if x is None:
            c()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn an_attribute_subject_is_the_subject_of_a_partial_match() {
    let source = text(
        r#"
if isinstance((obj).kind, int):
    a()
elif isinstance(obj.kind, str):
    b()
elif obj.kind is None:
    c()
"#,
    );
    let expected = text(
        r#"
match obj.kind:
    case int():
        a()
    case str():
        b()
    case _:
        if obj.kind is None:
            c()
"#,
    );
    assert_unsafe_rewrite(&source, &expected);
}

#[test]
fn the_rest_is_indented_two_levels_deeper_than_the_if_in_a_function() {
    let source = text(
        r#"
def describe(value):
    before = 1
    if isinstance(value, int):
        return "int"
    elif isinstance(value, (str, bytes)):
        total = 0
        for index in range(3):
            total += index
        return total
    elif value is None:
        for item in range(2):
            print(item)
        return "none"
    else:
        return "other"
    after = 2
"#,
    );
    let expected = text(
        r#"
def describe(value):
    before = 1
    match value:
        case int():
            return "int"
        case str() | bytes():
            total = 0
            for index in range(3):
                total += index
            return total
        case _:
            if value is None:
                for item in range(2):
                    print(item)
                return "none"
            else:
                return "other"
    after = 2
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn the_rest_of_a_chain_in_a_method_is_indented_by_its_own_depth() {
    let source = text(
        r#"
class Describer:
    def describe(self, value):
        if isinstance(value, int):
            return "int"
        elif isinstance(value, str):
            return "str"
        elif value is None:
            return "none"
        else:
            return "other"
"#,
    );
    let expected = text(
        r#"
class Describer:
    def describe(self, value):
        match value:
            case int():
                return "int"
            case str():
                return "str"
            case _:
                if value is None:
                    return "none"
                else:
                    return "other"
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn the_rest_of_a_chain_indented_by_tabs_keeps_its_tabs() {
    let source = tabs(
        r#"
def f(x):
»if isinstance(x, int):
»»return 1
»elif isinstance(x, str):
»»return 2
»elif x is None:
»»return 3
»else:
»»return 4
"#,
    );
    let expected = tabs(
        r#"
def f(x):
»match x:
»»case int():
»»»return 1
»»case str():
»»»return 2
»»case _:
»»»if x is None:
»»»»return 3
»»»else:
»»»»return 4
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn the_rest_of_a_chain_indented_by_a_tab_with_bodies_by_a_tab_and_spaces_keeps_the_tab_first() {
    let source = tabs(
        r#"
def f(x):
»if isinstance(x, int):
»    return 1
»elif isinstance(x, str):
»    return 2
»elif x is None:
»    return 3
»else:
»    return 4
"#,
    );
    let expected = tabs(
        r#"
def f(x):
»match x:
»    case int():
»        return 1
»    case str():
»        return 2
»    case _:
»        if x is None:
»            return 3
»        else:
»            return 4
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_crlf_partial_chain_gets_crlf_line_endings_only() {
    let source = PARTIAL.replace('\n', "\r\n");
    let expected = PARTIAL_MATCH.replace('\n', "\r\n");
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    let content = &diagnostic.fix.as_ref().expect("a fix is expected").edits()[0].content;
    assert_eq!(
        content.matches('\n').count(),
        content.matches("\r\n").count(),
        "a bare line feed in {content:?}"
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn the_fix_of_a_partial_chain_is_one_edit_over_the_whole_if_statement() {
    let source = format!("{PARTIAL}y = 1\n");
    let diagnostics = rule_diagnostics(&source);
    let fix = diagnostics[0].fix.as_ref().expect("a fix is expected");
    assert_eq!(fix.applicability(), Applicability::Safe);
    assert_eq!(fix.message(), Some(FIX_MESSAGE));
    let [edit] = fix.edits() else {
        panic!("one edit is expected, got {:?}", fix.edits());
    };
    let statement_end = source.len() - "y = 1\n".len() - 1;
    assert_eq!(offsets(edit), (0, statement_end));
    assert_eq!(edit.content, PARTIAL_MATCH.trim_end());
}

#[test]
fn comments_of_the_prefix_and_of_the_rest_are_kept() {
    let source = text(
        r#"
def f(x):
    if isinstance(x, int):  # int
        # an int
        return 1
    # between the arms
    elif isinstance(x, str):
        return 2  # a str
    elif x is None:  # why
        # a none
        return 3  # after its last statement
    else:  # anything else
        return 4
"#,
    );
    let diagnostics = rule_diagnostics(&source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?}");
    };
    let fix = diagnostic.fix.as_ref().expect("a fix is expected");
    assert_eq!(fix.applicability(), Applicability::Safe);
    let result = apply_fix(&source, diagnostic);
    assert_parses(&result);
    for kept in [
        "case int():  # int\n",
        "# an int\n",
        "# between the arms\n",
        "return 2  # a str\n",
        "if x is None:  # why\n",
        "# a none\n",
        "return 3  # after its last statement\n",
        "else:  # anything else\n",
    ] {
        assert!(result.contains(kept), "{kept:?} is lost in:\n{result}");
    }
    assert!(!result.contains("elif"), "no elif is left in:\n{result}");
}

#[test]
fn a_comment_after_the_colon_of_a_header_of_the_rest_is_kept_in_place() {
    let source = text(
        r#"
def f(value):
    if isinstance(value, int):
        return 1
    elif isinstance(value, str):
        return 2
    elif value is None:  # why
        return 3
    else:  # anything else
        return 4
"#,
    );
    let expected = text(
        r#"
def f(value):
    match value:
        case int():
            return 1
        case str():
            return 2
        case _:
            if value is None:  # why
                return 3
            else:  # anything else
                return 4
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_comment_between_the_keyword_and_the_colon_of_a_header_of_the_rest_is_kept() {
    let source = text(
        r#"
def f(x):
    if isinstance(x, int):
        return 1
    elif isinstance(x, str):
        return 2
    elif (  # why none
        x is None
    ):
        return 3
    else:
        return 4
"#,
    );
    let expected = text(
        r#"
def f(x):
    match x:
        case int():
            return 1
        case str():
            return 2
        case _:
            if (  # why none
                x is None
            ):
                return 3
            else:
                return 4
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_chain_nested_in_the_rest_is_moved_verbatim_by_the_outer_fix() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    if isinstance(y, int):
        c()
    elif isinstance(y, str):
        d()
    else:
        e()
else:
    f()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        a()
    case str():
        b()
    case _:
        if x is None:
            if isinstance(y, int):
                c()
            elif isinstance(y, str):
                d()
            else:
                e()
        else:
            f()
"#,
    );
    assert_eq!(rule_diagnostics(&source).len(), 2);
    assert_rewrite_at(&source, 0, Applicability::Safe, &expected);
}

#[test]
fn a_fixed_partial_chain_is_a_reparsed_match_and_is_not_reported_again() {
    let diagnostics = rule_diagnostics(PARTIAL);
    let result = apply_fix(PARTIAL, &diagnostics[0]);
    assert!(result.starts_with("match x:\n    case int():\n"));
    assert_parses(&result);
    assert!(rule_diagnostics(&result).is_empty());
}

// Applicability (check 3): the verdict of the prefix

#[test]
fn a_prefix_of_builtins_gives_a_safe_fix() {
    assert_applicability(PARTIAL, Applicability::Safe);
    assert_applicability(PARTIAL_CLASSES, Applicability::Safe);
}

#[test]
fn a_prefix_of_safe_classes_gives_a_safe_fix() {
    let source = format!(
        "class Shape:\n    pass\n\n\n{}",
        chain(&["isinstance(x, Shape)", "isinstance(x, str)", "x is None"])
    );
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn a_class_in_the_prefix_that_is_not_proven_gives_an_unsafe_fix() {
    for (label, source) in [
        (
            "dotted name",
            chain(&[
                "isinstance(x, numbers.Number)",
                "isinstance(x, str)",
                "x is None",
            ]),
        ),
        (
            "dotted name in the second arm",
            chain(&[
                "isinstance(x, int)",
                "isinstance(x, numbers.Number)",
                "x is None",
            ]),
        ),
        (
            "name bound nowhere",
            chain(&["isinstance(x, int)", "isinstance(x, Number)", "x is None"]),
        ),
        (
            "name in a tuple",
            chain(&[
                "isinstance(x, (int, Number))",
                "isinstance(x, str)",
                "x is None",
            ]),
        ),
        (
            "name in an or",
            chain(&[
                "isinstance(x, int) or isinstance(x, Number)",
                "isinstance(x, str)",
                "x is None",
            ]),
        ),
        (
            "safe class after the first position of a tuple",
            format!(
                "class Shape:\n    pass\n\n\n{}",
                chain(&[
                    "isinstance(x, (int, Shape))",
                    "isinstance(x, str)",
                    "x is None"
                ])
            ),
        ),
    ] {
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Unsafe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn a_dotted_class_in_the_prefix_gives_the_exact_unsafe_rewrite() {
    assert_unsafe_rewrite(PARTIAL_UNSAFE, PARTIAL_UNSAFE_MATCH);
}

#[test]
fn a_star_import_makes_a_partial_fix_unsafe() {
    let source = format!("from m import *\n{PARTIAL}");
    assert_unsafe_rewrite(&source, &format!("from m import *\n{PARTIAL_MATCH}"));
}

#[test]
fn a_star_import_makes_a_partial_fix_of_a_safe_class_unsafe_too() {
    let source = format!(
        "from m import *\n\n\nclass Shape:\n    pass\n\n\n{}",
        chain(&["isinstance(x, Shape)", "isinstance(x, str)", "x is None"])
    );
    assert_applicability(&source, Applicability::Unsafe);
}

#[test]
fn a_star_import_and_a_bound_isinstance_give_a_display_only_partial_fix() {
    let source = format!("from m import *\nisinstance = print\n{PARTIAL}");
    assert_applicability(&source, Applicability::DisplayOnly);
}

#[test]
fn binding_a_builtin_of_the_prefix_makes_a_partial_fix_unsafe() {
    for (label, form) in BINDING_FORMS {
        let source = format!("{}{PARTIAL_CLASSES}", binding(form, "int"));
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Unsafe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn binding_a_builtin_that_only_the_rest_uses_keeps_a_partial_fix_safe() {
    for (label, form) in BINDING_FORMS {
        let source = format!("{}{PARTIAL_CLASSES}", binding(form, "float"));
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Safe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn a_builtin_redefined_by_exactly_one_plain_module_level_class_is_a_safe_class_in_a_partial_chain()
{
    let source = format!("class int:\n    pass\n\n\n{PARTIAL_CLASSES}");
    assert_applicability(&source, Applicability::Safe);
}

#[test]
fn isinstance_bound_in_the_module_gives_a_display_only_partial_fix_with_the_rewrite_attached() {
    for (label, form) in BINDING_FORMS {
        let source = format!("{}{PARTIAL_CLASSES}", binding(form, "isinstance"));
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1, "{label}: {diagnostics:?}\n{source}");
        let fix = diagnostics[0]
            .fix
            .as_ref()
            .unwrap_or_else(|| panic!("{label}: the rewrite is attached to:\n{source}"));
        assert_eq!(fix.applicability(), Applicability::DisplayOnly, "{label}");
        let [edit] = fix.edits() else {
            panic!("{label}: one edit is expected, got {:?}", fix.edits());
        };
        assert_eq!(edit.content, PARTIAL_CLASSES_MATCH.trim_end(), "{label}");
    }
}

#[test]
fn isinstance_bound_after_a_partial_chain_gives_a_display_only_fix() {
    let source = format!("{PARTIAL}isinstance = print\n");
    assert_display_only_rewrite(&source, &format!("{PARTIAL_MATCH}isinstance = print\n"));
}

#[test]
fn a_patch_naming_no_single_builtin_gives_a_partial_chain_a_display_only_fix() {
    for (label, form) in EVERY_BUILTIN_REBOUND_FORMS {
        let source = format!("{form}{PARTIAL_CLASSES}");
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1, "{label}: {diagnostics:?}\n{source}");
        let fix = diagnostics[0]
            .fix
            .as_ref()
            .unwrap_or_else(|| panic!("{label}: the rewrite is attached to:\n{source}"));
        assert_eq!(fix.applicability(), Applicability::DisplayOnly, "{label}");
        let [edit] = fix.edits() else {
            panic!("{label}: one edit is expected, got {:?}", fix.edits());
        };
        assert_eq!(edit.content, PARTIAL_CLASSES_MATCH.trim_end(), "{label}");
    }
}

#[test]
fn harmless_statements_keep_a_partial_fix_safe() {
    for (label, form) in HARMLESS_FORMS {
        let source = format!("{form}{PARTIAL_CLASSES}");
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Safe),
            "{label}:\n{source}"
        );
    }
}

#[test]
fn a_class_in_the_rest_does_not_change_the_verdict() {
    for rest in [
        "isinstance(x, numbers.Number)",
        "isinstance(x, Number)",
        "isinstance(x, (int, Number))",
        "isinstance(x, NUMBERS)",
        "isinstance(x, float) or isinstance(x, collections.abc.Mapping)",
        "isinstance(x, float, bytes)",
        "isinstance(x, classinfo=float)",
        "isinstance(x, type(None))",
        "isinstance(x, bytes | str)",
    ] {
        let source = format!(
            "{}elif {rest}:\n    pass\n",
            chain(&["isinstance(x, int)", "isinstance(x, str)", "x is None",])
        );
        assert_eq!(
            applicability_of(&source),
            Some(Applicability::Safe),
            "{rest}:\n{source}"
        );
    }
}

#[test]
fn an_imported_class_used_by_an_isinstance_arm_of_the_rest_keeps_the_fix_safe() {
    let source = text(
        r#"
from numbers import Number
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
elif isinstance(x, Number):
    d()
else:
    e()
"#,
    );
    let expected = text(
        r#"
from numbers import Number
match x:
    case int():
        a()
    case str():
        b()
    case _:
        if x is None:
            c()
        elif isinstance(x, Number):
            d()
        else:
            e()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_bound_class_of_the_rest_does_not_make_the_fix_unsafe_but_a_bound_class_of_the_prefix_does() {
    let rest = format!("float = 1\n{PARTIAL_CLASSES}");
    assert_applicability(&rest, Applicability::Safe);
    let prefix = format!("str = 1\n{PARTIAL_CLASSES}");
    assert_applicability(&prefix, Applicability::Unsafe);
}

// Applicability: the text of the whole statement, the rest included

#[test]
fn a_body_on_a_header_line_of_the_prefix_gives_a_display_only_partial_rewrite() {
    let source = text(
        r#"
if isinstance(x, int): a()
elif isinstance(x, str): b()
elif x is None:
    c()
else:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case int(): a()
    case str(): b()
    case _:
        if x is None:
            c()
        else:
            d()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_body_on_a_header_line_of_the_rest_gives_a_display_only_partial_rewrite() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None: c()
else: d()
"#,
    );
    let expected = text(
        r#"
match x:
    case int():
        a()
    case str():
        b()
    case _:
        if x is None: c()
        else: d()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_backslash_line_continuation_in_a_body_of_the_prefix_or_of_the_rest_gives_a_display_only_fix() {
    let in_the_prefix = text(
        r#"
if isinstance(x, int):
    total = 1 + \
        2
elif isinstance(x, str):
    b()
elif x is None:
    c()
"#,
    );
    assert_applicability(&in_the_prefix, Applicability::DisplayOnly);
    let in_the_rest = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    total = 1 + \
        2
else:
    d()
"#,
    );
    assert_applicability(&in_the_rest, Applicability::DisplayOnly);
}

#[test]
fn a_line_continuation_in_the_rest_beats_an_unsafe_prefix() {
    let source = text(
        r#"
if isinstance(x, numbers.Number):
    a()
elif isinstance(x, str):
    b()
elif x is None: c()
"#,
    );
    assert_applicability(&source, Applicability::DisplayOnly);
}

#[test]
fn a_comment_between_a_keyword_and_the_colon_of_a_header_of_the_prefix_gets_no_fix() {
    let in_the_if = text(
        r#"
if (isinstance(x, int)  # int
        or isinstance(x, float)):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
"#,
    );
    assert_reported_without_a_fix(&in_the_if);
    let in_an_elif = text(
        r#"
if isinstance(x, int):
    a()
elif (  # why str
    isinstance(x, str)
):
    b()
elif x is None:
    c()
else:
    d()
"#,
    );
    assert_reported_without_a_fix(&in_an_elif);
}

#[test]
fn a_comment_in_a_header_of_the_prefix_beats_every_other_kind_in_a_partial_chain() {
    let source = text(
        r#"
isinstance = print
if (isinstance(x, numbers.Number)  # a comment
        or isinstance(x, int)):
    a()
elif isinstance(x, str): b()
elif x is None:
    c()
"#,
    );
    assert_reported_without_a_fix(&source);
}

#[test]
fn a_multi_line_string_in_a_body_gets_no_fix_in_the_prefix_and_in_the_rest() {
    let in_the_prefix = text(
        r#"
if isinstance(x, int):
    text = """first
    second"""
elif isinstance(x, str):
    b()
elif x is None:
    c()
"#,
    );
    assert_reported_without_a_fix(&in_the_prefix);
    let in_an_arm_of_the_rest = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    text = """first
    second"""
else:
    d()
"#,
    );
    assert_reported_without_a_fix(&in_an_arm_of_the_rest);
    let in_the_else = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
else:
    text = """first
    second"""
"#,
    );
    assert_reported_without_a_fix(&in_the_else);
}

#[test]
fn a_bracket_continuation_at_column_zero_in_the_rest_gets_no_fix() {
    let source = text(
        r#"
def f(x):
    if isinstance(x, int):
        return 1
    elif isinstance(x, str):
        return 2
    elif x is None:
        return [
"a",
        ]
    else:
        return 4
"#,
    );
    assert_reported_without_a_fix(&source);
}

// fix_source: which fixes of a partial chain are applied

#[test]
fn a_safe_partial_fix_is_applied_by_a_plain_fix_and_is_stable() {
    let result = fixed(PARTIAL, false);
    assert_eq!(result.fixed, 1);
    assert_eq!(result.introduced_syntax_error, None);
    assert_eq!(result.source, PARTIAL_MATCH);
    assert!(
        result.diagnostics.is_empty(),
        "got {:?}",
        result.diagnostics
    );
    let again = fixed(&result.source, false);
    assert_eq!(again.fixed, 0);
    assert_eq!(again.source, result.source);
}

#[test]
fn an_unsafe_partial_fix_needs_unsafe_fixes_and_is_then_stable() {
    let plain = fixed(PARTIAL_UNSAFE, false);
    assert_eq!(plain.fixed, 0);
    assert_eq!(plain.source, PARTIAL_UNSAFE);
    let remaining: Vec<&Diagnostic> = plain.diagnostics.iter().filter(|d| is_knr002(d)).collect();
    assert_eq!(remaining.len(), 1, "got {remaining:?}");
    assert_eq!(
        remaining[0].fix.as_ref().map(|fix| fix.applicability()),
        Some(Applicability::Unsafe)
    );
    let both = fixed(PARTIAL_UNSAFE, true);
    assert_eq!(both.fixed, 1);
    assert_eq!(both.introduced_syntax_error, None);
    assert_eq!(both.source, PARTIAL_UNSAFE_MATCH);
    let again = fixed(&both.source, true);
    assert_eq!(again.fixed, 0);
    assert_eq!(again.source, both.source);
}

#[test]
fn an_unsafe_class_in_the_rest_does_not_hold_back_a_plain_fix() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    c()
elif isinstance(x, numbers.Number):
    d()
"#,
    );
    let result = fixed(&source, false);
    assert_eq!(result.fixed, 1);
    assert!(result.source.starts_with("match x:\n"));
    assert!(
        result
            .source
            .contains("elif isinstance(x, numbers.Number):")
    );
    assert_parses(&result.source);
}

#[test]
fn a_display_only_partial_chain_is_never_applied() {
    let source = format!("isinstance = print\n{PARTIAL}");
    for unsafe_fixes in [false, true] {
        let result = fixed(&source, unsafe_fixes);
        assert_eq!(result.fixed, 0, "unsafe_fixes {unsafe_fixes}");
        assert_eq!(result.source, source, "unsafe_fixes {unsafe_fixes}");
        let remaining: Vec<&Diagnostic> =
            result.diagnostics.iter().filter(|d| is_knr002(d)).collect();
        assert_eq!(remaining.len(), 1, "got {remaining:?}");
        assert_eq!(
            remaining[0].fix.as_ref().map(|fix| fix.applicability()),
            Some(Applicability::DisplayOnly)
        );
    }
}

#[test]
fn a_partial_chain_without_a_fix_is_left_alone() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x is None:
    text = """first
    second"""
"#,
    );
    assert_reported_without_a_fix(&source);
    for unsafe_fixes in [false, true] {
        let result = fixed(&source, unsafe_fixes);
        assert_eq!(result.fixed, 0);
        assert_eq!(result.source, source);
    }
}

#[test]
fn an_equality_chain_in_the_rest_is_converted_by_the_next_pass_and_the_result_is_stable() {
    let source = text(
        r#"
if isinstance(x, int):
    a()
elif isinstance(x, str):
    b()
elif x == "a":
    c()
elif x == "b":
    d()
elif x == "c":
    e()
"#,
    );
    let diagnostics = lint(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert!(is_knr002(&diagnostics[0]), "got {diagnostics:?}");
    let result = fixed(&source, true);
    assert_eq!(result.introduced_syntax_error, None);
    assert!(
        result.source.starts_with(
            "match x:\n    case int():\n        a()\n    case str():\n        b()\n    case _:\n        match x:\n            case \"a\":\n"
        ),
        "got:\n{}",
        result.source
    );
    assert!(!result.source.contains("elif"), "got:\n{}", result.source);
    assert_parses(&result.source);
    let again = fixed(&result.source, true);
    assert_eq!(again.fixed, 0);
    assert_eq!(again.source, result.source);
}

#[test]
fn a_partial_chain_in_a_knr001_arm_is_converted_and_stable() {
    let source = text(
        r#"
def f(status, kind):
    if status == 1:
        if isinstance(kind, int):
            return "a"
        elif isinstance(kind, str):
            return "b"
        elif kind is None:
            return "c"
    elif status == 2:
        return "two"
    else:
        return "other"
"#,
    );
    let result = fixed(&source, false);
    assert_eq!(result.introduced_syntax_error, None);
    assert_eq!(result.fixed, 2);
    assert!(
        result.source.contains("case int():"),
        "got:\n{}",
        result.source
    );
    assert!(
        result.source.contains("case _:\n"),
        "got:\n{}",
        result.source
    );
    assert!(
        !result.source.contains("isinstance"),
        "got:\n{}",
        result.source
    );
    assert_parses(&result.source);
    let again = fixed(&result.source, false);
    assert_eq!(again.fixed, 0);
    assert_eq!(again.source, result.source);
}

// The fixture: the partial cases

/// The row of the `if` of every `partial_*` function of the fixture: the line below the
/// `# expect: KNR002` marker inside the function.
fn partial_fixture_rows() -> Vec<usize> {
    let lines: Vec<&str> = FIXTURE.lines().collect();
    let mut rows = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if !line.starts_with("def partial_") {
            continue;
        }
        let marker = lines[index + 1..]
            .iter()
            .take_while(|next| !next.starts_with("def ") && !next.starts_with("class "))
            .position(|next| next.trim() == "# expect: KNR002")
            .unwrap_or_else(|| panic!("no `# expect: KNR002` in `{line}`"));
        rows.push(index + marker + 3);
    }
    rows
}

#[test]
fn the_fixture_has_many_partial_cases_and_all_are_reported() {
    let rows = partial_fixture_rows();
    assert!(rows.len() >= 25, "{} partial cases", rows.len());
    let map = SourceMap::new(FIXTURE);
    let reported: BTreeSet<usize> = lint(FIXTURE)
        .iter()
        .map(|d| map.location(d.range.start()).row)
        .collect();
    for row in rows {
        assert!(reported.contains(&row), "row {row} is not reported");
    }
}

#[test]
fn the_flipped_fixture_cases_are_renamed_partial_and_none_is_marked_ok() {
    let lines: Vec<&str> = FIXTURE.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        if line.trim().starts_with("# ok:") {
            let function = lines[..index]
                .iter()
                .rev()
                .find(|line| line.starts_with("def "))
                .expect("a marker sits in a function");
            assert!(
                !function.starts_with("def partial_"),
                "{function} is marked ok"
            );
        }
    }
    for name in [
        "keyword_argument",
        "one_argument",
        "three_arguments",
        "union_in_the_last_arm",
        "negated_isinstance_in_the_last_arm",
        "isinstance_then_is_none",
    ] {
        assert!(
            !FIXTURE.contains(&format!("def {name}(")),
            "{name} is a partial case now and is renamed"
        );
    }
}

#[test]
fn the_partial_cases_of_the_fixture_hold_every_kind_of_fix() {
    let map = SourceMap::new(FIXTURE);
    let rows: BTreeSet<usize> = partial_fixture_rows().into_iter().collect();
    let applicabilities: Vec<Option<Applicability>> = lint(FIXTURE)
        .iter()
        .filter(|d| rows.contains(&map.location(d.range.start()).row))
        .map(|d| d.fix.as_ref().map(|fix| fix.applicability()))
        .collect();
    for expected in [
        Some(Applicability::Safe),
        Some(Applicability::Unsafe),
        Some(Applicability::DisplayOnly),
        None,
    ] {
        assert!(
            applicabilities.contains(&expected),
            "the partial cases hold no diagnostic with the fix {expected:?}"
        );
    }
}

#[test]
fn a_partial_case_of_the_fixture_is_fixed_to_a_wildcard_with_the_rest_inside() {
    let result = fixed(FIXTURE, true);
    assert!(
        result.source.contains(
            "        case _:\n            if value is None:\n                return \"none\"\n"
        ),
        "no partial rewrite in the fixed fixture"
    );
}
