//! Tests of KNR001 on a partial chain, through `lint_source` and `fix_source`: a chain whose first
//! arms fit the rule and whose next arm does not. On a target from 3.10 on, the arms that fit
//! become `case` arms and the rest of the chain, from the first arm that does not fit, goes
//! verbatim under `case _:` (its `elif` becomes `if`), two levels deeper than the `if`.

use std::path::Path;

use knar_diagnostics::{Applicability, Diagnostic};
use knar_python::parser::parse_module;

use crate::{
    ChainOptions, FixResult, LinterSettings, PythonVersion, RuleOptions, fix_source, lint_source,
};

// Helpers

const CODE: &str = "KNR001";

const FIX_MESSAGE: &str = "Convert to `match`";

/// A test source written as a raw string that starts on the line after the opening quotes.
fn text(raw: &str) -> String {
    raw.strip_prefix('\n').unwrap_or(raw).to_string()
}

fn crlf(raw: &str) -> String {
    text(raw).replace('\n', "\r\n")
}

fn match_message(subject: &str) -> String {
    format!("Convert `if`/`elif` chain on `{subject}` to `match`")
}

fn duplicate_message(subject: &str, value: &str) -> String {
    format!(
        "{}; `{value}` is compared more than once",
        match_message(subject)
    )
}

fn with_min_branches(min_branches: usize) -> LinterSettings {
    LinterSettings {
        rule_options: RuleOptions {
            if_chain_to_match: ChainOptions { min_branches },
            ..RuleOptions::default()
        },
        ..LinterSettings::default()
    }
}

fn at_version(target_version: PythonVersion) -> LinterSettings {
    LinterSettings {
        target_version,
        ..LinterSettings::default()
    }
}

/// The KNR001 diagnostics of `source`; the source must have no syntax error.
fn knr001_with(source: &str, settings: &LinterSettings) -> Vec<Diagnostic> {
    let diagnostics = lint_source(Path::new("a.py"), source, settings);
    if let Some(error) = diagnostics.iter().find(|d| d.kind.code().is_none()) {
        panic!("a syntax error is not expected, got {error:?} in:\n{source}");
    }
    diagnostics
        .into_iter()
        .filter(|d| d.kind.code().is_some_and(|code| code.as_str() == CODE))
        .collect()
}

fn knr001(source: &str) -> Vec<Diagnostic> {
    knr001_with(source, &LinterSettings::default())
}

fn fix_with(source: &str, settings: &LinterSettings, unsafe_fixes: bool) -> FixResult {
    fix_source(Path::new("a.py"), source, settings, unsafe_fixes)
}

fn assert_parses(source: &str) {
    if let Err(error) = parse_module(source) {
        panic!("the result does not parse ({error:?}):\n{source}");
    }
}

/// `source` is reported once, with `message`, on its first header. The fix has the given
/// applicability, one edit that turns `source` into `expected`, and the result parses. A safe fix
/// is applied by `fix_source` and the result is stable; an unsafe one only with unsafe fixes; a
/// display-only one never.
fn assert_rewrite_with(
    source: &str,
    settings: &LinterSettings,
    message: &str,
    applicability: Applicability,
    expected: &str,
) {
    let diagnostics = knr001_with(source, settings);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?} for:\n{source}");
    };
    assert_eq!(diagnostic.message, message, "for:\n{source}");
    let header = &source[diagnostic.range];
    assert!(
        header.starts_with("if ") && header.ends_with(':'),
        "the diagnostic covers the first header, got {header:?} for:\n{source}"
    );
    let fix = diagnostic
        .fix
        .as_ref()
        .unwrap_or_else(|| panic!("a fix is expected on {diagnostic:?} in:\n{source}"));
    assert_eq!(fix.applicability(), applicability, "for:\n{source}");
    assert_eq!(fix.message(), Some(FIX_MESSAGE));
    let [edit] = fix.edits() else {
        panic!("the fix holds exactly one edit, got {:?}", fix.edits());
    };
    assert_eq!(
        edit.range.start(),
        diagnostic.range.start(),
        "the edit starts at the `if` keyword"
    );
    let (start, end) = (
        usize::from(edit.range.start()),
        usize::from(edit.range.end()),
    );
    let fixed = format!("{}{}{}", &source[..start], edit.content, &source[end..]);
    assert_eq!(fixed, expected, "the rewrite of:\n{source}");
    assert_parses(&fixed);

    if applicability == Applicability::Safe {
        let result = fix_with(source, settings, false);
        assert_eq!(result.introduced_syntax_error, None);
        assert_eq!(result.fixed, 1, "one fix, and the result is stable");
        assert_eq!(result.source, expected);
    } else if applicability == Applicability::Unsafe {
        let result = fix_with(source, settings, false);
        assert_eq!(result.fixed, 0, "an Unsafe fix is applied only on request");
        assert_eq!(result.source, source);
        let result = fix_with(source, settings, true);
        assert_eq!(result.introduced_syntax_error, None);
        assert_eq!(result.fixed, 1, "one fix, and the result is stable");
        assert_eq!(result.source, expected);
    } else {
        let result = fix_with(source, settings, true);
        assert_eq!(result.fixed, 0, "a {applicability:?} fix is never applied");
        assert_eq!(result.source, source);
    }
}

/// The chain is on `x` and reported with the base message.
fn assert_rewrite(source: &str, applicability: Applicability, expected: &str) {
    assert_rewrite_with(
        source,
        &LinterSettings::default(),
        &match_message("x"),
        applicability,
        expected,
    );
}

fn assert_safe_rewrite(source: &str, expected: &str) {
    assert_rewrite(source, Applicability::Safe, expected);
}

fn assert_display_only_rewrite(source: &str, expected: &str) {
    assert_rewrite(source, Applicability::DisplayOnly, expected);
}

/// The chain is reported once, with the base message, and has no fix at all.
fn assert_reported_without_a_fix(source: &str) {
    let diagnostics = knr001(source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected, got {diagnostics:?} for:\n{source}");
    };
    assert_eq!(diagnostic.message, match_message("x"), "for:\n{source}");
    assert_eq!(diagnostic.fix, None, "no fix for:\n{source}");
}

fn assert_not_reported_with(source: &str, settings: &LinterSettings) {
    let diagnostics = knr001_with(source, settings);
    assert!(
        diagnostics.is_empty(),
        "not reported, got {diagnostics:?} for:\n{source}"
    );
    for unsafe_fixes in [false, true] {
        let result = fix_with(source, settings, unsafe_fixes);
        assert_eq!(result.fixed, 0, "for:\n{source}");
        assert_eq!(result.source, source);
    }
}

fn assert_not_reported(source: &str) {
    assert_not_reported_with(source, &LinterSettings::default());
}

/// Two arms that fit (`x == 1`, `x == 2`), then `bad`, then an `else`.
fn ends_the_prefix(bad: &str) -> (String, String) {
    let source = format!(
        "if x == 1:\n    a()\nelif x == 2:\n    b()\nelif {bad}:\n    c()\nelse:\n    d()\n"
    );
    let expected = format!(
        "match x:\n    case 1:\n        a()\n    case 2:\n        b()\n    case _:\n        if {bad}:\n            c()\n        else:\n            d()\n"
    );
    (source, expected)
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

fn with_else(mut source: String) -> String {
    source.push_str("else:\n    pass\n");
    source
}

// Reported, with the message, the range and the title of a whole chain

#[test]
fn a_chain_whose_last_arm_does_not_fit_is_reported_with_a_safe_fix() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == LIMIT:
            c()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn the_message_names_the_subject_of_the_prefix_and_an_attribute_chain_subject_with_an_unsafe_fix() {
    let source = text(
        r#"
if self.kind == 1:
    a()
elif self.kind == 2:
    b()
elif self.kind == LIMIT:
    c()
"#,
    );
    let expected = text(
        r#"
match self.kind:
    case 1:
        a()
    case 2:
        b()
    case _:
        if self.kind == LIMIT:
            c()
"#,
    );
    assert_rewrite_with(
        &source,
        &LinterSettings::default(),
        &match_message("self.kind"),
        Applicability::Unsafe,
        &expected,
    );
}

#[test]
fn the_diagnostic_covers_the_first_header_and_not_the_remainder() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
    c()
"#,
    );
    let diagnostics = knr001(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(&source[diagnostics[0].range], "if x == 1:");

    let source = text(
        r#"
def f(x):
    if (x == 1
            or x == 3):
        a()
    elif x == 2:
        b()
    elif x == LIMIT:
        c()
"#,
    );
    let diagnostics = knr001(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        &source[diagnostics[0].range],
        "if (x == 1\n            or x == 3):"
    );
}

#[test]
fn a_partial_chain_is_reported_once() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == 3:
    c()
elif x == LIMIT:
    d()
elif x == 5:
    e()
else:
    f()
"#,
    );
    let diagnostics = knr001(&source);
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
}

// The arm that ends the prefix: every unsupported shape

#[test]
fn an_unsupported_arm_ends_the_prefix_and_the_rest_goes_under_the_wildcard() {
    let conditions = [
        "y == 3",
        "x == LIMIT",
        "LIMIT == x",
        "x == other.value()",
        "x != 3",
        "x not in (3, 4)",
        "x is not None",
        "x is Color.RED",
        "x < 3",
        "x >= 3",
        "get() == 3",
        "get(x) == 3",
        "(y := x) == 3",
        "x == (y := 3)",
        "isinstance(x, int)",
        "x == 3 and y == 4",
        "x == 3 or y == 4",
        "x in (3, LIMIT)",
        "x in items",
        "x in ()",
        "not x",
        "x",
        "x[0] == 3",
        "x == +3",
        "x == f\"a\"",
        "x == (3, 4)",
    ];
    for condition in conditions {
        let (source, expected) = ends_the_prefix(condition);
        assert_safe_rewrite(&source, &expected);
    }
}

#[test]
fn an_arm_with_a_different_subject_ends_the_prefix_even_when_later_arms_match() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif y == 3:
    c()
elif x == 4:
    d()
else:
    e()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if y == 3:
            c()
        elif x == 4:
            d()
        else:
            e()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

// The arm that ends the prefix: every arm whose own shape makes today's chain display-only

#[test]
fn an_arm_that_would_make_the_whole_chain_display_only_ends_the_prefix() {
    let conditions = [
        "x == True",
        "x == False",
        "x == None",
        "True == x",
        "None == x",
        "x == 3 or x == None",
        "x in (3, None)",
        "x in [3, True]",
        "x in (False,)",
        "x in {3, 4}",
        "x in {3}",
        "x == 3 or x in {4, 5}",
        "x in (3, 4.5)",
        "x in [3, 4j]",
        "x in (-2.5,)",
        "1.5 == x",
        "-2.5 == x",
        "1j == x",
        "x == 3 or 2.5 == x",
    ];
    for condition in conditions {
        let (source, expected) = ends_the_prefix(condition);
        assert_safe_rewrite(&source, &expected);
    }
}

#[test]
fn the_same_arms_first_in_the_chain_still_give_a_display_only_chain() {
    let conditions = [
        "x == True",
        "None == x",
        "x in (3, None)",
        "x in {3, 4}",
        "x in (3, 4.5)",
        "1.5 == x",
        "1j == x",
    ];
    for condition in conditions {
        let source = chain(&[condition, "x == 5", "x == 6"]);
        let diagnostics = knr001(&source);
        let [diagnostic] = &diagnostics[..] else {
            panic!("one diagnostic is expected, got {diagnostics:?} for:\n{source}");
        };
        assert_eq!(diagnostic.message, match_message("x"), "{condition}");
        let fix = diagnostic.fix.as_ref().expect("a display-only fix");
        assert_eq!(
            fix.applicability(),
            Applicability::DisplayOnly,
            "{condition}"
        );
        assert!(
            fix.edits()[0].content.starts_with("match x:\n    case "),
            "{condition}: {:?}",
            fix.edits()[0].content
        );
        assert!(
            !fix.edits()[0].content.contains("case _:\n        if "),
            "{condition}: the whole chain is the match, not a partial one"
        );
    }
}

#[test]
fn a_dotted_name_compared_first_ends_the_prefix() {
    for condition in ["Color.RED == x", "mod.Color.RED == x"] {
        let (source, expected) = ends_the_prefix(condition);
        assert_safe_rewrite(&source, &expected);
    }
}

#[test]
fn an_arm_that_stays_safe_does_not_end_the_prefix() {
    let source = text(
        r#"
if x == 1:
    a()
elif 2 == x:
    b()
elif "a" == x:
    c()
elif b"a" == x:
    d()
elif x == 1.5:
    e()
elif x == Color.RED:
    f()
elif x in (7, "b"):
    g()
elif x == LIMIT:
    h()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case "a":
        c()
    case b"a":
        d()
    case 1.5:
        e()
    case Color.RED:
        f()
    case 7 | "b":
        g()
    case _:
        if x == LIMIT:
            h()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

// The prefix and the remainder

#[test]
fn the_patterns_of_the_prefix_are_the_ones_of_a_whole_chain() {
    let source = text(
        r#"
if x == 1 or x == 2:
    a()
elif x in (3, 4):
    b()
elif x is None:
    c()
elif x is True:
    d()
elif x == Color.RED:
    e()
elif x == LIMIT:
    f()
else:
    g()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1 | 2:
        a()
    case 3 | 4:
        b()
    case None:
        c()
    case True:
        d()
    case Color.RED:
        e()
    case _:
        if x == LIMIT:
            f()
        else:
            g()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_remainder_keeps_its_elif_arms_and_its_else() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == True:
    c()
elif x == 4:
    d()
elif x in (5, 6):
    e()
else:
    f()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == True:
            c()
        elif x == 4:
            d()
        elif x in (5, 6):
            e()
        else:
            f()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_remainder_without_an_else_has_none() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == True:
    c()
elif x == 4:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == True:
            c()
        elif x == 4:
            d()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_remainder_of_one_arm_is_a_plain_if() {
    let (source, expected) = ends_the_prefix("x == LIMIT");
    let source = source.replace("else:\n    d()\n", "");
    let expected = expected.replace("        else:\n            d()\n", "");
    assert!(!source.contains("else"), "{source}");
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn the_bad_arm_can_come_after_many_arms() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == 3:
    c()
elif x == 4:
    d()
elif x == 5:
    e()
elif x == LIMIT:
    f()
elif x == 7:
    g()
else:
    h()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case 3:
        c()
    case 4:
        d()
    case 5:
        e()
    case _:
        if x == LIMIT:
            f()
        elif x == 7:
            g()
        else:
            h()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_value_repeated_in_the_remainder_is_a_duplicate_and_the_fix_is_display_only() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == True:
    c()
elif x == 1:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == True:
            c()
        elif x == 1:
            d()
"#,
    );
    assert_rewrite_with(
        &source,
        &LinterSettings::default(),
        &duplicate_message("x", "1"),
        Applicability::DisplayOnly,
        &expected,
    );
}

#[test]
fn a_remainder_that_holds_a_nested_chain_is_moved_verbatim() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
    if y == 1:
        c()
    else:
        d()
else:
    e()
"#,
    );
    let diagnostics = knr001(&source);
    assert_eq!(diagnostics.len(), 1, "the nested chain has two arms");
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == LIMIT:
            if y == 1:
                c()
            else:
                d()
        else:
            e()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

// Comments and layout

#[test]
fn a_comment_in_a_header_of_the_remainder_is_kept() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif (  # why limit
    x == LIMIT
):
    c()
else:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if (  # why limit
            x == LIMIT
        ):
            c()
        else:
            d()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn comments_after_the_colons_and_in_the_remainder_are_kept() {
    let source = text(
        r#"
if x == 1:  # one
    a()
elif x == 2:  # two
    b()
elif x == LIMIT:  # limit
    # about c
    c()
# before the else
else:  # other
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:  # one
        a()
    case 2:  # two
        b()
    case _:
        if x == LIMIT:  # limit
            # about c
            c()
        # before the else
        else:  # other
            d()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn blank_lines_in_the_remainder_get_no_trailing_whitespace() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
    c()

    d()
else:
    e()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == LIMIT:
            c()

            d()
        else:
            e()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_multi_line_body_in_the_remainder_keeps_its_relative_indentation() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
    for i in y:
        if i:
            c(i)
    d(
        1,
    )
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == LIMIT:
            for i in y:
                if i:
                    c(i)
            d(
                1,
            )
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_chain_in_a_function_moves_its_remainder_two_units_deeper_than_the_if() {
    let source = text(
        r#"
def f(x):
    for y in x:
        if y == 1:
            a()
        elif y == 2:
            b()
        elif y == LIMIT:
            c()
        else:
            d()
"#,
    );
    let expected = text(
        r#"
def f(x):
    for y in x:
        match y:
            case 1:
                a()
            case 2:
                b()
            case _:
                if y == LIMIT:
                    c()
                else:
                    d()
"#,
    );
    assert_rewrite_with(
        &source,
        &LinterSettings::default(),
        &match_message("y"),
        Applicability::Safe,
        &expected,
    );
}

#[test]
fn a_tab_indented_chain_gets_tabs_in_its_remainder() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        a()
    elif x == 2:
        b()
    elif x == LIMIT:
        c()
    else:
        d()
"#,
    )
    .replace("    ", "\t");
    let expected = text(
        r#"
def f(x):
    match x:
        case 1:
            a()
        case 2:
            b()
        case _:
            if x == LIMIT:
                c()
            else:
                d()
"#,
    )
    .replace("    ", "\t");
    assert!(
        !expected.contains("    "),
        "the expected text uses tabs only"
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn a_crlf_chain_gets_crlf_line_endings_only() {
    let source = crlf(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
    c()

    d()
else:
    e()
"#,
    );
    let expected = crlf(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == LIMIT:
            c()

            d()
        else:
            e()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

#[test]
fn code_around_a_partial_chain_is_untouched() {
    let source = text(
        r#"
def f(x):
    before()
    if x == 1:
        a()
    elif x == 2:
        b()
    elif x == LIMIT:
        c()  # last
    after()
"#,
    );
    let expected = text(
        r#"
def f(x):
    before()
    match x:
        case 1:
            a()
        case 2:
            b()
        case _:
            if x == LIMIT:
                c()  # last
    after()
"#,
    );
    assert_safe_rewrite(&source, &expected);
}

// The verdict of the prefix

#[test]
fn a_duplicate_in_the_prefix_is_named_and_the_fix_is_display_only() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == 1:
    c()
elif x == LIMIT:
    d()
else:
    e()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case 1:
        c()
    case _:
        if x == LIMIT:
            d()
        else:
            e()
"#,
    );
    assert_rewrite_with(
        &source,
        &LinterSettings::default(),
        &duplicate_message("x", "1"),
        Applicability::DisplayOnly,
        &expected,
    );
}

#[test]
fn a_duplicate_inside_one_membership_of_the_prefix_is_display_only() {
    let source = text(
        r#"
if x in (1, 2):
    a()
elif x == 3:
    b()
elif x in (4, 2):
    c()
elif x == True:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1 | 2:
        a()
    case 3:
        b()
    case 4 | 2:
        c()
    case _:
        if x == True:
            d()
"#,
    );
    assert_rewrite_with(
        &source,
        &LinterSettings::default(),
        &duplicate_message("x", "2"),
        Applicability::DisplayOnly,
        &expected,
    );
}

/// Two arms that fit (`x == 1`, `x == 2`), then the arms of `rest` (each with a `pass` body).
fn prefix_then(rest: &[&str]) -> (String, String) {
    let mut source = String::from("if x == 1:\n    a()\nelif x == 2:\n    b()\n");
    let mut expected =
        String::from("match x:\n    case 1:\n        a()\n    case 2:\n        b()\n    case _:\n");
    for (index, condition) in rest.iter().enumerate() {
        let keyword = if index == 0 { "if" } else { "elif" };
        source.push_str(&format!("elif {condition}:\n    c()\n"));
        expected.push_str(&format!(
            "        {keyword} {condition}:\n            c()\n"
        ));
    }
    (source, expected)
}

#[test]
fn a_value_repeated_in_a_remainder_arm_is_a_duplicate_whatever_the_arm_before_it() {
    let cases = [
        // (remainder conditions, the repeated value named by the message)
        (vec!["x == None", "x == 1"], "1"),
        (vec!["x == None", "x in (5, 2)"], "2"),
        (vec!["x == None", "x in [5, 1]"], "1"),
        (vec!["x == None", "x == 7 or x == 1"], "1"),
        (vec!["x == None", "x in {5, 2}"], "2"),
        (vec!["x == None", "x == 0x1"], "0x1"),
        (vec!["foo()", "x == 1"], "1"),
        (vec!["x == LIMIT", "x == 2"], "2"),
        (vec!["y == 3", "x != 4", "x in (8, 1)"], "1"),
        (vec!["x == None", "x in {1, 2}"], "1"),
        (vec!["x in {1, 2}"], "1"),
    ];
    for (rest, value) in cases {
        let (source, expected) = prefix_then(&rest);
        assert_rewrite_with(
            &source,
            &LinterSettings::default(),
            &duplicate_message("x", value),
            Applicability::DisplayOnly,
            &expected,
        );
    }
}

#[test]
fn a_remainder_arm_that_does_not_parse_against_the_subject_never_counts() {
    let cases = [
        vec!["x == None", "y == 1"],
        vec!["x == None", "x == LIMIT"],
        vec!["x == None", "LIMIT == x"],
        vec!["x == None", "x == 1 or y == 2"],
        vec!["x == None", "x in (1, LIMIT)"],
        vec!["foo()", "x != 1"],
        vec!["x == None", "isinstance(x, int)", "y == 2"],
        vec!["x == None", "x == 3"],
    ];
    for rest in cases {
        let (source, expected) = prefix_then(&rest);
        assert_safe_rewrite(&source, &expected);
    }
}

#[test]
fn a_backslash_continuation_in_the_prefix_makes_the_fix_display_only() {
    let source = text(
        r#"
if x == 1:
    total = 1 + \
        2
elif x == 2:
    b()
elif x == LIMIT:
    c()
else:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        total = 1 + \
            2
    case 2:
        b()
    case _:
        if x == LIMIT:
            c()
        else:
            d()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_backslash_continuation_in_the_remainder_makes_the_fix_display_only() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
    total = 1 + \
        2
else:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == LIMIT:
            total = 1 + \
                2
        else:
            d()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_body_on_a_header_line_in_the_prefix_makes_the_fix_display_only() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2: b()
elif x == LIMIT:
    c()
else:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2: b()
    case _:
        if x == LIMIT:
            c()
        else:
            d()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_body_on_a_header_line_in_the_remainder_makes_the_fix_display_only() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT: c()
else: d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == LIMIT: c()
        else: d()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_multi_line_string_in_the_prefix_gives_no_fix() {
    let source = text(
        r#"
if x == 1:
    text = """first
    second"""
elif x == 2:
    b()
elif x == LIMIT:
    c()
else:
    d()
"#,
    );
    assert_reported_without_a_fix(&source);
}

#[test]
fn a_multi_line_string_in_the_remainder_gives_no_fix() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
    c()
else:
    text = '''
    last
    '''
"#,
    );
    assert_reported_without_a_fix(&source);
}

#[test]
fn a_comment_in_a_header_of_the_prefix_gives_no_fix() {
    let source = text(
        r#"
if x == 1:
    a()
elif (  # why two
    x == 2
):
    b()
elif x == LIMIT:
    c()
else:
    d()
"#,
    );
    assert_reported_without_a_fix(&source);

    let source = text(
        r#"
if (x == 1  # one
        or x == 2):
    a()
elif x == 3:
    b()
elif x == LIMIT:
    c()
"#,
    );
    assert_reported_without_a_fix(&source);
}

// Today's behaviour stands when no prefix qualifies

#[test]
fn a_singleton_in_the_first_arm_gives_the_whole_chain_display_only() {
    let source = text(
        r#"
if x == True:
    a()
elif x == 2:
    b()
elif x == 3:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case True:
        a()
    case 2:
        b()
    case 3:
        c()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_singleton_in_the_second_arm_of_three_gives_the_whole_chain_display_only() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == True:
    b()
elif x == 3:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case True:
        b()
    case 3:
        c()
"#,
    );
    assert_display_only_rewrite(&source, &expected);

    let source = text(
        r#"
if x == 1:
    a()
elif x == True:
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case True:
        b()
    case _:
        c()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_set_in_the_second_arm_of_four_gives_the_whole_chain_display_only() {
    let source = text(
        r#"
if x == 1:
    a()
elif x in {2, 3}:
    b()
elif x == 4:
    c()
elif x == 5:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2 | 3:
        b()
    case 4:
        c()
    case 5:
        d()
"#,
    );
    assert_display_only_rewrite(&source, &expected);
}

#[test]
fn a_bare_name_is_not_reported_when_fewer_than_two_arms_precede_it() {
    for bare in ["LIMIT", "limit_value", "_"] {
        let condition = format!("x == {bare}");
        let condition = condition.as_str();
        assert_not_reported(&chain(&[condition, "x == 2", "x == 3"]));
        assert_not_reported(&chain(&["x == 1", condition, "x == 3"]));
        assert_not_reported(&with_else(chain(&["x == 1", condition])));
        assert_not_reported(&chain(&["x == 1", condition, "x == 3", "x == 4"]));
        assert_not_reported(&chain(&[condition, "x == 2", "x == 3", "x == 4"]));
    }
}

#[test]
fn an_unsupported_arm_is_not_reported_when_fewer_than_two_arms_precede_it() {
    let conditions = [
        "y == 2",
        "x != 2",
        "x is not None",
        "get() == 2",
        "isinstance(x, int)",
        "x == 2 and y == 3",
        "x == (y := 2)",
    ];
    for condition in conditions {
        assert_not_reported(&chain(&[condition, "x == 2", "x == 3"]));
        assert_not_reported(&chain(&["x == 1", condition, "x == 3"]));
        assert_not_reported(&chain(&["x == 1", condition, "x == 3", "x == 4", "x == 5"]));
        assert_not_reported(&with_else(chain(&["x == 1", condition])));
    }
}

#[test]
fn a_chain_of_unsupported_arms_only_is_not_reported() {
    assert_not_reported(&chain(&["x == A", "x == B", "x == C"]));
    assert_not_reported(&with_else(chain(&["x != 1", "x != 2"])));
}

#[test]
fn a_two_arm_chain_is_not_reported_by_default() {
    assert_not_reported(&chain(&["x == 1", "x == LIMIT"]));
    assert_not_reported(&with_else(chain(&["x == 1"])));
}

// min-branches: the wildcard counts as an arm

#[test]
fn with_a_minimum_of_two_one_arm_and_the_wildcard_are_enough() {
    let settings = with_min_branches(2);
    let source = text(
        r#"
if x == 1:
    a()
elif x == LIMIT:
    b()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case _:
        if x == LIMIT:
            b()
"#,
    );
    assert_rewrite_with(
        &source,
        &settings,
        &match_message("x"),
        Applicability::Safe,
        &expected,
    );

    let source = text(
        r#"
if x == 1:
    a()
elif x == LIMIT:
    b()
else:
    c()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case _:
        if x == LIMIT:
            b()
        else:
            c()
"#,
    );
    assert_rewrite_with(
        &source,
        &settings,
        &match_message("x"),
        Applicability::Safe,
        &expected,
    );
}

#[test]
fn with_a_minimum_of_two_a_singleton_in_the_second_arm_is_a_safe_partial_chain() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == True:
    b()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case _:
        if x == True:
            b()
"#,
    );
    assert_rewrite_with(
        &source,
        &with_min_branches(2),
        &match_message("x"),
        Applicability::Safe,
        &expected,
    );
}

#[test]
fn with_a_minimum_of_two_an_unsupported_first_arm_is_not_reported() {
    let settings = with_min_branches(2);
    assert_not_reported_with(&chain(&["x == LIMIT", "x == 2"]), &settings);
    assert_not_reported_with(&chain(&["x == True", "x == LIMIT"]), &settings);
    assert_not_reported_with("if x == LIMIT:\n    pass\n", &settings);
}

#[test]
fn with_a_minimum_of_four_a_two_arm_prefix_is_not_enough() {
    let settings = with_min_branches(4);
    assert_not_reported_with(
        &with_else(chain(&["x == 1", "x == 2", "x == LIMIT"])),
        &settings,
    );
    assert_not_reported_with(
        &chain(&["x == 1", "x == 2", "x == LIMIT", "x == 4"]),
        &settings,
    );
}

#[test]
fn with_a_minimum_of_four_a_three_arm_prefix_and_the_wildcard_are_enough() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == 3:
    c()
elif x == LIMIT:
    d()
"#,
    );
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case 3:
        c()
    case _:
        if x == LIMIT:
            d()
"#,
    );
    assert_rewrite_with(
        &source,
        &with_min_branches(4),
        &match_message("x"),
        Applicability::Safe,
        &expected,
    );
}

#[test]
fn with_a_minimum_of_four_a_short_prefix_leaves_the_whole_chain_display_only() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == True:
    c()
elif x == 4:
    d()
"#,
    );
    let expected_whole = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case True:
        c()
    case 4:
        d()
"#,
    );
    assert_rewrite_with(
        &source,
        &with_min_branches(4),
        &match_message("x"),
        Applicability::DisplayOnly,
        &expected_whole,
    );

    let expected_partial = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == True:
            c()
        elif x == 4:
            d()
"#,
    );
    assert_safe_rewrite(&source, &expected_partial);
}

// Target version

#[test]
fn a_partial_chain_is_not_reported_below_python_3_10() {
    let source = text(
        r#"
if x == 1:
    one()
elif x == 2:
    two()
elif x == LIMIT:
    limit()
else:
    other()
"#,
    );
    for version in [PythonVersion::PY38, PythonVersion::PY39] {
        assert_not_reported_with(&source, &at_version(version));
    }
    assert_eq!(
        knr001_with(&source, &at_version(PythonVersion::PY310)).len(),
        1,
        "the control: 3.10 reports it"
    );
}

#[test]
fn a_partial_chain_is_not_reported_below_python_3_10_with_a_singleton_arm() {
    let source = text(
        r#"
if x == 1:
    one()
elif x == 2:
    two()
elif x == True:
    true()
"#,
    );
    for version in [PythonVersion::PY38, PythonVersion::PY39] {
        assert_not_reported_with(&source, &at_version(version));
    }
}

#[test]
fn a_partial_chain_is_reported_from_python_3_10_on() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
    c()
"#,
    );
    for version in [
        PythonVersion::PY310,
        PythonVersion::PY311,
        PythonVersion::PY312,
        PythonVersion::PY313,
        PythonVersion::PY314,
    ] {
        let diagnostics = knr001_with(&source, &at_version(version));
        assert_eq!(diagnostics.len(), 1, "{version:?}: {diagnostics:?}");
        assert_eq!(diagnostics[0].message, match_message("x"), "{version:?}");
        assert_eq!(
            diagnostics[0].fix.as_ref().map(|fix| fix.applicability()),
            Some(Applicability::Safe),
            "{version:?}"
        );
    }
}

#[test]
fn the_dict_dispatch_of_a_whole_chain_is_unchanged_below_python_3_10() {
    let source = text(
        r#"
if x == 1:
    one()
elif x == 2:
    two()
elif x == 3:
    three()
else:
    other()
"#,
    );
    for version in [PythonVersion::PY38, PythonVersion::PY39] {
        let diagnostics = knr001_with(&source, &at_version(version));
        let [diagnostic] = &diagnostics[..] else {
            panic!("{version:?}: one diagnostic is expected, got {diagnostics:?}");
        };
        assert_eq!(
            diagnostic.message, "Convert `if`/`elif` chain on `x` to a dict dispatch",
            "{version:?}"
        );
        assert_eq!(
            diagnostic.fix.as_ref().map(|fix| fix.applicability()),
            Some(Applicability::Unsafe),
            "{version:?}"
        );
    }
}

// Suppression, form feeds and tabs

#[test]
fn a_noqa_comment_on_the_if_line_suppresses_a_partial_chain() {
    let source = text(
        r#"
if x == 1:  # noqa: KNR001
    a()
elif x == 2:
    b()
elif x == LIMIT:
    c()
"#,
    );
    assert_not_reported(&source);
    assert_eq!(
        knr001(&source.replace("  # noqa: KNR001", "")).len(),
        1,
        "the control: without the comment the chain is reported"
    );
}

#[test]
fn a_form_feed_only_in_the_remainder_gives_no_fix() {
    let source = "\
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
\x0c    c()
else:
    d()
";
    assert_parses(source);
    assert_reported_without_a_fix(source);
}

#[test]
fn a_tab_indented_remainder_under_a_four_space_unit_is_fixed_exactly() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == LIMIT:
»c()
else:
»d()
"#,
    )
    .replace('»', "\t");
    let expected = text(
        r#"
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if x == LIMIT:
        »c()
        else:
        »d()
"#,
    )
    .replace('»', "\t");
    assert!(source.contains("\tc()") && expected.contains("        \tc()"));
    assert_safe_rewrite(&source, &expected);
}
