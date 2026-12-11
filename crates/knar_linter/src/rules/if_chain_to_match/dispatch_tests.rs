//! Tests of KNR001 on a target below Python 3.10, where its fix is a dict dispatch, through
//! `lint_source` and `fix_source`. From 3.10 on the fix is a `match` statement and is tested in
//! the tests of the rule itself.

use std::collections::BTreeSet;
use std::path::Path;

use insta::assert_snapshot;
use knar_diagnostics::{Applicability, Diagnostic};
use knar_python::parser::parse_module;

use crate::{FixResult, LinterSettings, PythonVersion, SourceMap, fix_source, lint_source};

// Helpers

const CODE: &str = "KNR001";

const FIXTURE: &str = include_str!("../../../../../resources/test/fixtures/KNR001_py39.py");

const DISPATCH_VERSIONS: [PythonVersion; 2] = [PythonVersion::PY38, PythonVersion::PY39];

fn dispatch_message(subject: &str) -> String {
    format!("Convert `if`/`elif` chain on `{subject}` to a dict dispatch")
}

fn match_message(subject: &str) -> String {
    format!("Convert `if`/`elif` chain on `{subject}` to `match`")
}

/// A test source written as a raw string that starts on the line after the opening quotes.
fn text(raw: &str) -> String {
    raw.strip_prefix('\n').unwrap_or(raw).to_string()
}

/// A test source with `»` standing for a tab.
fn tabs(raw: &str) -> String {
    text(raw).replace('»', "\t")
}

fn crlf(raw: &str) -> String {
    text(raw).replace('\n', "\r\n")
}

fn settings(version: PythonVersion) -> LinterSettings {
    LinterSettings {
        target_version: version,
        ..LinterSettings::default()
    }
}

/// The KNR001 diagnostics of `source` for `version`; the source must have no syntax error.
fn knr001(version: PythonVersion, source: &str) -> Vec<Diagnostic> {
    let diagnostics = lint_source(Path::new("a.py"), source, &settings(version));
    if let Some(error) = diagnostics.iter().find(|d| d.kind.code().is_none()) {
        panic!("a syntax error is not expected, got {error:?} in:\n{source}");
    }
    diagnostics
        .into_iter()
        .filter(|d| d.kind.code().is_some_and(|code| code.as_str() == CODE))
        .collect()
}

fn fix_at(version: PythonVersion, source: &str, unsafe_fixes: bool) -> FixResult {
    fix_source(Path::new("a.py"), source, &settings(version), unsafe_fixes)
}

/// The chain is reported once and `--fix --unsafe-fixes` turns `source` into `expected` on every
/// target the dispatch serves; the output parses and fixing it again changes nothing.
fn assert_rewrites(source: &str, expected: &str) {
    for version in DISPATCH_VERSIONS {
        let diagnostics = knr001(version, source);
        assert_eq!(
            diagnostics.len(),
            1,
            "{version:?}: one report is expected for:\n{source}\ngot {diagnostics:?}"
        );
        let result = fix_at(version, source, true);
        assert_eq!(result.introduced_syntax_error, None, "{version:?}");
        assert_eq!(result.fixed, 1, "{version:?}: fixed for:\n{source}");
        assert_eq!(result.source, expected, "{version:?}");
        if let Err(error) = parse_module(&result.source) {
            panic!(
                "{version:?}: the result does not parse ({error:?}):\n{}",
                result.source
            );
        }
        let again = fix_at(version, &result.source, true);
        assert_eq!(again.fixed, 0, "{version:?}: the dispatch is not a chain");
        assert_eq!(again.source, result.source, "{version:?}");
    }
}

/// The chain is reported on 3.10 (so it is a chain KNR001 knows), but on 3.8 and 3.9 it is not
/// reported and nothing is fixed, with or without unsafe fixes.
fn assert_not_reported(source: &str) {
    let control = knr001(PythonVersion::PY310, source);
    assert_eq!(
        control.len(),
        1,
        "the control: 3.10 reports the chain once, got {control:?} for:\n{source}"
    );
    for version in DISPATCH_VERSIONS {
        let diagnostics = knr001(version, source);
        assert!(
            diagnostics.is_empty(),
            "{version:?}: not reported, got {diagnostics:?} for:\n{source}"
        );
        for unsafe_fixes in [false, true] {
            let result = fix_at(version, source, unsafe_fixes);
            assert_eq!(result.fixed, 0, "{version:?}");
            assert_eq!(result.source, source, "{version:?}");
        }
    }
}

/// `if`/`elif` arms with the given conditions, each a call `arm<N>()`, and `other()` as else.
fn expression_chain(conditions: &[&str]) -> String {
    let mut source = String::new();
    for (index, condition) in conditions.iter().enumerate() {
        let keyword = if index == 0 { "if" } else { "elif" };
        source.push_str(&format!("{keyword} {condition}:\n    arm{index}()\n"));
    }
    source.push_str("else:\n    other()\n");
    source
}

/// A chain on `x` with the four bodies (the last one is the else), under `header`. A body of
/// several lines is written relative to its own indentation.
fn chain_in(header: &str, bodies: [&str; 4]) -> String {
    let body = |index: usize| -> String {
        bodies[index]
            .lines()
            .map(|line| format!("        {line}\n"))
            .collect()
    };
    format!(
        "{header}\n    if x == 1:\n{}    elif x == 2:\n{}    elif x == 3:\n{}    else:\n{}",
        body(0),
        body(1),
        body(2),
        body(3)
    )
}

fn in_function(bodies: [&str; 4]) -> String {
    chain_in("def f(x):", bodies)
}

fn in_loop(bodies: [&str; 4]) -> String {
    chain_in("for x in items:", bodies)
}

// The rewrite, exactly

#[test]
fn the_example_of_the_guide_becomes_a_dict_dispatch() {
    let source = text(
        r#"
if status == 200:
    handle_ok()
elif status == 404 or status == 410:
    handle_missing()
elif status in (500, 502, 503):
    retry()
else:
    fail(status)
"#,
    );
    let expected = text(
        r#"
{
    503: lambda: retry(),
    502: lambda: retry(),
    500: lambda: retry(),
    410: lambda: handle_missing(),
    404: lambda: handle_missing(),
    200: lambda: handle_ok(),
}.get(status, lambda: fail(status))()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_chain_in_a_function_is_rewritten_at_its_indentation() {
    let source = text(
        r#"
def handle(status):
    if status == 1:
        one()
    elif status == 2:
        two()
    elif status == 3:
        three()
    else:
        other()
    return status
"#,
    );
    let expected = text(
        r#"
def handle(status):
    {
        3: lambda: three(),
        2: lambda: two(),
        1: lambda: one(),
    }.get(status, lambda: other())()
    return status
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_chain_in_a_method_is_rewritten_at_its_indentation() {
    let source = text(
        r#"
class Handler:
    def handle(self, status):
        if status == 1:
            one()
        elif status == 2:
            two()
        elif status == 3:
            three()
        else:
            other()
"#,
    );
    let expected = text(
        r#"
class Handler:
    def handle(self, status):
        {
            3: lambda: three(),
            2: lambda: two(),
            1: lambda: one(),
        }.get(status, lambda: other())()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_chain_in_a_function_indented_with_tabs_is_rewritten_with_tabs() {
    let source = tabs(
        r#"
def handle(status):
»if status == 1:
»»one()
»elif status == 2:
»»two()
»elif status == 3:
»»three()
»else:
»»other()
"#,
    );
    let expected = tabs(
        r#"
def handle(status):
»{
»»3: lambda: three(),
»»2: lambda: two(),
»»1: lambda: one(),
»}.get(status, lambda: other())()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_chain_in_a_method_indented_with_tabs_is_rewritten_with_tabs() {
    let source = tabs(
        r#"
class Handler:
»def handle(self, status):
»»if status == 1:
»»»return one()
»»elif status == 2:
»»»return two()
»»elif status == 3:
»»»return three()
»»else:
»»»return other()
"#,
    );
    let expected = tabs(
        r#"
class Handler:
»def handle(self, status):
»»return {
»»»3: lambda: three(),
»»»2: lambda: two(),
»»»1: lambda: one(),
»»}.get(status, lambda: other())()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn the_indentation_unit_is_taken_from_the_file() {
    let source = text(
        r#"
def handle(status):
  if status == 1:
    one()
  elif status == 2:
    two()
  elif status == 3:
    three()
"#,
    );
    let expected = text(
        r#"
def handle(status):
  {
    3: lambda: three(),
    2: lambda: two(),
    1: lambda: one(),
  }.get(status, lambda: None)()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_file_with_crlf_line_endings_is_rewritten_with_crlf_only() {
    let source = crlf(
        r#"
def handle(status):
    if status == 1:
        one()
    elif status == 2:
        two()
    elif status == 3:
        three()
    else:
        other()
"#,
    );
    let expected = crlf(
        r#"
def handle(status):
    {
        3: lambda: three(),
        2: lambda: two(),
        1: lambda: one(),
    }.get(status, lambda: other())()
"#,
    );

    assert_rewrites(&source, &expected);
    let result = fix_at(PythonVersion::PY39, &source, true);
    assert!(
        !result.source.replace("\r\n", "").contains('\n'),
        "a bare line feed is left in the output"
    );
}

#[test]
fn a_chain_of_returns_becomes_a_return_of_the_dispatch() {
    let source = text(
        r#"
def f(status):
    if status == 1:
        return a()
    elif status == 2:
        return b()
    elif status == 3:
        return c()
    else:
        return d()
"#,
    );
    let expected = text(
        r#"
def f(status):
    return {
        3: lambda: c(),
        2: lambda: b(),
        1: lambda: a(),
    }.get(status, lambda: d())()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_chain_of_expressions_without_an_else_defaults_to_none() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == 3:
    c()
"#,
    );
    let expected = text(
        r#"
{
    3: lambda: c(),
    2: lambda: b(),
    1: lambda: a(),
}.get(x, lambda: None)()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn in_and_or_arms_spread_one_key_per_value_and_the_keys_are_reversed() {
    let source = text(
        r#"
if x in (1, 2):
    a()
elif x == 3 or x == 4:
    b()
elif x in [5, 6]:
    c()
else:
    d()
"#,
    );
    let expected = text(
        r#"
{
    6: lambda: c(),
    5: lambda: c(),
    4: lambda: b(),
    3: lambda: b(),
    2: lambda: a(),
    1: lambda: a(),
}.get(x, lambda: d())()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn an_or_of_in_tests_and_comparisons_spreads_in_source_order() {
    let source = text(
        r#"
if x == 1 or x in (2, 3) or x == 4:
    a()
elif x == 5:
    b()
elif x == 6:
    c()
"#,
    );
    let expected = text(
        r#"
{
    6: lambda: c(),
    5: lambda: b(),
    4: lambda: a(),
    3: lambda: a(),
    2: lambda: a(),
    1: lambda: a(),
}.get(x, lambda: None)()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn dotted_names_are_keys_and_an_attribute_chain_is_the_subject() {
    let source = text(
        r#"
if obj.kind == Color.RED:
    a()
elif obj.kind == Color.GREEN:
    b()
elif obj.kind == mod.Color.BLUE:
    c()
else:
    d()
"#,
    );
    let expected = text(
        r#"
{
    mod.Color.BLUE: lambda: c(),
    Color.GREEN: lambda: b(),
    Color.RED: lambda: a(),
}.get(obj.kind, lambda: d())()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn keys_of_every_literal_kind_are_sliced_from_the_source() {
    let source = text(
        r#"
if x == -1:
    a()
elif x == "s":
    b()
elif x == b"b":
    c()
elif x == 1.5:
    d()
"#,
    );
    let expected = text(
        r#"
{
    1.5: lambda: d(),
    b"b": lambda: c(),
    "s": lambda: b(),
    -1: lambda: a(),
}.get(x, lambda: None)()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_literal_compared_first_is_the_same_key() {
    let source = text(
        r#"
if 1 == x:
    a()
elif "a" == x:
    b()
elif b"a" == x:
    c()
"#,
    );
    let expected = text(
        r#"
{
    b"a": lambda: c(),
    "a": lambda: b(),
    1: lambda: a(),
}.get(x, lambda: None)()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_body_is_the_source_text_of_its_expression() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        return a(1, key=2) if x else None
    elif x == 2:
        return [i for i in items]
    elif x == 3:
        return {"k": x}
    else:
        return b(
            x,
        )
"#,
    );
    let expected = text(
        r#"
def f(x):
    return {
        3: lambda: {"k": x},
        2: lambda: [i for i in items],
        1: lambda: a(1, key=2) if x else None,
    }.get(x, lambda: b(
            x,
        ))()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_chain_in_a_loop_in_a_function_is_rewritten() {
    let source = text(
        r#"
def f(items, x):
    for item in items:
        if x == 1:
            a(item)
        elif x == 2:
            b(item)
        elif x == 3:
            c(item)
"#,
    );
    let expected = text(
        r#"
def f(items, x):
    for item in items:
        {
            3: lambda: c(item),
            2: lambda: b(item),
            1: lambda: a(item),
        }.get(x, lambda: None)()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_comment_outside_the_chain_is_kept() {
    let source = text(
        r#"
def f(x):
    # the dispatch
    if x == 1:
        return a()
    elif x == 2:
        return b()
    elif x == 3:
        return c()
    else:
        return d()
    # after
"#,
    );
    let expected = text(
        r#"
def f(x):
    # the dispatch
    return {
        3: lambda: c(),
        2: lambda: b(),
        1: lambda: a(),
    }.get(x, lambda: d())()
    # after
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_call_with_arguments_in_a_body_is_kept_in_the_lambda() {
    let source = text(
        r#"
if status == 1:
    calls.append("one")
elif status == 2:
    calls.append("two")
elif status == 3:
    calls.append("three")
"#,
    );
    let expected = text(
        r#"
{
    3: lambda: calls.append("three"),
    2: lambda: calls.append("two"),
    1: lambda: calls.append("one"),
}.get(status, lambda: None)()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn explicit_arguments_of_super_vars_dir_and_locals_are_allowed() {
    let source = text(
        r#"
class Child(Base):
    def run(self, x):
        if x == 1:
            return super(Child, self).run(1)
        elif x == 2:
            return vars(self)
        elif x == 3:
            return dir(self)
        else:
            return locals_of(self)
"#,
    );
    let expected = text(
        r#"
class Child(Base):
    def run(self, x):
        return {
            3: lambda: dir(self),
            2: lambda: vars(self),
            1: lambda: super(Child, self).run(1),
        }.get(x, lambda: locals_of(self))()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_chain_in_a_method_of_a_class_in_a_class_body_is_not_in_a_class_body() {
    let source = text(
        r#"
def f(x):
    class Local:
        def run(self, x):
            if x == 1:
                return a()
            elif x == 2:
                return b()
            elif x == 3:
                return c()
            else:
                return d()
"#,
    );
    let expected = text(
        r#"
def f(x):
    class Local:
        def run(self, x):
            return {
                3: lambda: c(),
                2: lambda: b(),
                1: lambda: a(),
            }.get(x, lambda: d())()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn an_unparenthesised_tuple_body_is_parenthesised_in_the_lambda() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        return a, b
    elif x == 2:
        return *c, d
    elif x == 3:
        return e(), g()
    else:
        return h, i
"#,
    );
    let expected = text(
        r#"
def f(x):
    return {
        3: lambda: (e(), g()),
        2: lambda: (*c, d),
        1: lambda: (a, b),
    }.get(x, lambda: (h, i))()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn an_unparenthesised_tuple_expression_statement_is_parenthesised_in_the_lambda() {
    let source = text(
        r#"
if x == 1:
    f(), g()
elif x == 2:
    h(), i()
elif x == 3:
    j(), k()
else:
    l(), m()
"#,
    );
    let expected = text(
        r#"
{
    3: lambda: (j(), k()),
    2: lambda: (h(), i()),
    1: lambda: (f(), g()),
}.get(x, lambda: (l(), m()))()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_parenthesised_tuple_body_is_not_parenthesised_again() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        return (a, b)
    elif x == 2:
        return (*c, d)
    elif x == 3:
        return (e(),)
    else:
        return (h, i)
"#,
    );
    let expected = text(
        r#"
def f(x):
    return {
        3: lambda: (e(),),
        2: lambda: (*c, d),
        1: lambda: (a, b),
    }.get(x, lambda: (h, i))()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn a_one_element_unparenthesised_tuple_body_keeps_its_comma() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        return a,
    elif x == 2:
        return b,
    elif x == 3:
        return c(),
    else:
        return d,
"#,
    );
    let expected = text(
        r#"
def f(x):
    return {
        3: lambda: (c(),),
        2: lambda: (b,),
        1: lambda: (a,),
    }.get(x, lambda: (d,))()
"#,
    );

    assert_rewrites(&source, &expected);
}

// The diagnostic

#[test]
fn the_message_names_the_subject_and_the_dict_dispatch() {
    let source = text(
        r#"
def f(status, obj):
    if status == 1:
        return a()
    elif status == 2:
        return b()
    elif status == 3:
        return c()
    else:
        return d()
"#,
    );
    for version in DISPATCH_VERSIONS {
        let diagnostics = knr001(version, &source);
        let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(messages, [dispatch_message("status")], "{version:?}");
    }

    let attribute = text(
        r#"
if obj.kind == 1:
    a()
elif obj.kind == 2:
    b()
elif obj.kind == 3:
    c()
"#,
    );
    let diagnostics = knr001(PythonVersion::PY39, &attribute);
    let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(messages, [dispatch_message("obj.kind")]);
}

#[test]
fn the_dispatch_fix_is_one_unsafe_edit_that_replaces_the_whole_statement() {
    let source = text(
        r#"
def f(status):
    if status == 1:
        return a()
    elif status == 2:
        return b()
    elif status == 3:
        return c()
    else:
        return d()
"#,
    );
    for version in DISPATCH_VERSIONS {
        let diagnostics = knr001(version, &source);
        let [diagnostic] = diagnostics.as_slice() else {
            panic!("{version:?}: one diagnostic is expected, got {diagnostics:?}");
        };
        let fix = diagnostic
            .fix
            .as_ref()
            .unwrap_or_else(|| panic!("{version:?}: a fix is expected on {diagnostic:?}"));
        assert_eq!(fix.applicability(), Applicability::Unsafe, "{version:?}");
        let [edit] = fix.edits() else {
            panic!(
                "{version:?}: exactly one edit is expected, got {:?}",
                fix.edits()
            );
        };
        let start = usize::from(edit.range.start());
        let end = usize::from(edit.range.end());
        assert_eq!(edit.range.start(), diagnostic.range.start(), "{version:?}");
        assert_eq!(&source[start..start + 2], "if", "{version:?}");
        assert_eq!(
            &source[end..],
            "\n",
            "{version:?}: up to the end of the last body"
        );
    }
}

#[test]
fn a_plain_fix_leaves_the_file_unchanged_and_the_report_stays() {
    let source = text(
        r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == 3:
    c()
"#,
    );
    for version in DISPATCH_VERSIONS {
        let result = fix_at(version, &source, false);
        assert_eq!(result.fixed, 0, "{version:?}");
        assert_eq!(result.source, source, "{version:?}");
        let remaining: Vec<&Diagnostic> = result
            .diagnostics
            .iter()
            .filter(|d| d.kind.code().is_some_and(|code| code.as_str() == CODE))
            .collect();
        assert_eq!(remaining.len(), 1, "{version:?}: still reported");
    }
}

// Target versions

#[test]
fn python_3_7_has_no_knr001() {
    let source = expression_chain(&["x == 1", "x == 2", "x == 3"]);
    let diagnostics = lint_source(Path::new("a.py"), &source, &settings(PythonVersion::PY37));
    assert!(diagnostics.is_empty(), "got {diagnostics:?}");
    for unsafe_fixes in [false, true] {
        let result = fix_at(PythonVersion::PY37, &source, unsafe_fixes);
        assert_eq!(result.fixed, 0);
        assert_eq!(result.source, source);
    }
}

#[test]
fn python_3_8_and_3_9_give_the_same_dispatch() {
    let source = expression_chain(&["x == 1", "x in (2, 3)", "x == 4 or x == 5"]);
    let on_38 = fix_at(PythonVersion::PY38, &source, true);
    let on_39 = fix_at(PythonVersion::PY39, &source, true);
    assert_eq!(on_38.fixed, 1);
    assert_eq!(on_38.source, on_39.source);
    assert_ne!(on_38.source, source);
}

#[test]
fn python_3_10_and_later_keep_the_match_fix() {
    let source = text(
        r#"
if status == 200:
    handle_ok()
elif status == 404:
    handle_missing()
elif status == 500:
    retry()
"#,
    );
    for version in [PythonVersion::PY310, PythonVersion::PY312] {
        let diagnostics = knr001(version, &source);
        let [diagnostic] = diagnostics.as_slice() else {
            panic!("{version:?}: one diagnostic is expected, got {diagnostics:?}");
        };
        assert_eq!(diagnostic.message, match_message("status"), "{version:?}");
        let fix = diagnostic.fix.as_ref().expect("a fix");
        assert_eq!(fix.applicability(), Applicability::Safe, "{version:?}");

        let result = fix_at(version, &source, false);
        assert_eq!(result.fixed, 1, "{version:?}: the match fix is safe");
        assert!(
            result.source.starts_with("match status:\n    case 200:\n"),
            "{version:?}: got\n{}",
            result.source
        );
        assert!(!result.source.contains("lambda"), "{version:?}");
    }
}

// Every arm is one statement, all of one kind

#[test]
fn an_arm_with_several_statements_is_not_reported() {
    assert_not_reported(&in_function(["a()\nb()", "c()", "d()", "e()"]));
    assert_not_reported(&in_function(["a()", "c()", "d()\ne()", "f()"]));
    assert_not_reported(&in_function(["a()", "c()", "d()", "e()\nf()"]));
    assert_not_reported(&in_function(["a(); b()", "c()", "d()", "e()"]));
    assert_not_reported(&in_function([
        "a()\nreturn b()",
        "return c()",
        "return d()",
        "return e()",
    ]));
}

#[test]
fn an_assignment_arm_is_not_reported() {
    assert_not_reported(&in_function(["a()", "y = b()", "c()", "d()"]));
    assert_not_reported(&in_function(["a()", "b()", "c()", "y += d()"]));
    assert_not_reported(&in_function(["y: int = a()", "b()", "c()", "d()"]));
}

#[test]
fn a_raise_arm_is_not_reported() {
    assert_not_reported(&in_function(["a()", "b()", "raise ValueError(x)", "d()"]));
    assert_not_reported(&in_function([
        "return a()",
        "return b()",
        "return c()",
        "raise ValueError(x)",
    ]));
}

#[test]
fn a_pass_arm_is_not_reported() {
    assert_not_reported(&in_function(["a()", "pass", "c()", "d()"]));
    assert_not_reported(&in_function(["a()", "b()", "c()", "pass"]));
}

#[test]
fn a_del_arm_is_not_reported() {
    assert_not_reported(&in_function(["a()", "b()", "del y", "d()"]));
}

#[test]
fn a_break_arm_is_not_reported() {
    assert_not_reported(&in_loop(["a()", "break", "c()", "d()"]));
}

#[test]
fn a_continue_arm_is_not_reported() {
    assert_not_reported(&in_loop(["a()", "b()", "c()", "continue"]));
}

#[test]
fn an_arm_with_a_nested_block_is_not_reported() {
    assert_not_reported(&in_function(["a()", "for i in y:\n    b(i)", "c()", "d()"]));
    assert_not_reported(&in_function(["a()", "b()", "if y:\n    c()", "d()"]));
    assert_not_reported(&in_function(["a()", "b()", "c()", "with y:\n    d()"]));
    assert_not_reported(&in_function(["while y:\n    a()", "b()", "c()", "d()"]));
    assert_not_reported(&in_function([
        "try:\n    a()\nexcept E:\n    b()",
        "c()",
        "d()",
        "e()",
    ]));
}

#[test]
fn arms_that_mix_expressions_and_returns_are_not_reported() {
    assert_not_reported(&in_function(["a()", "return b()", "c()", "d()"]));
    assert_not_reported(&in_function([
        "return a()",
        "b()",
        "return c()",
        "return d()",
    ]));
    assert_not_reported(&in_function(["a()", "b()", "c()", "return d()"]));
    assert_not_reported(&in_function([
        "return a()",
        "return b()",
        "return c()",
        "d()",
    ]));
}

#[test]
fn a_chain_of_returns_without_an_else_is_not_reported() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        return a()
    elif x == 2:
        return b()
    elif x == 3:
        return c()
    return d()
"#,
    );
    assert_not_reported(&source);
}

#[test]
fn a_bare_return_arm_is_not_reported() {
    assert_not_reported(&in_function([
        "return a()",
        "return",
        "return c()",
        "return d()",
    ]));
    assert_not_reported(&in_function([
        "return a()",
        "return b()",
        "return c()",
        "return",
    ]));
}

// SIM116's case: every arm returns a literal

#[test]
fn a_chain_whose_arms_all_return_literals_is_not_reported() {
    for literal in [
        ["1", "2", "3", "4"],
        ["\"a\"", "\"b\"", "\"c\"", "\"d\""],
        ["b\"a\"", "b\"b\"", "b\"c\"", "b\"d\""],
        ["1.5", "2.5", "3.5", "4.5"],
        ["True", "False", "None", "True"],
        ["1", "\"b\"", "None", "b\"d\""],
    ] {
        let bodies = literal.map(|value| format!("return {value}"));
        let bodies: [&str; 4] = [&bodies[0], &bodies[1], &bodies[2], &bodies[3]];
        assert_not_reported(&in_function(bodies));
    }
}

#[test]
fn literal_arms_with_a_call_in_the_else_are_reported() {
    let source = in_function(["return 1", "return \"two\"", "return b\"3\"", "return d()"]);
    let expected = text(
        r#"
def f(x):
    return {
        3: lambda: b"3",
        2: lambda: "two",
        1: lambda: 1,
    }.get(x, lambda: d())()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn literal_arms_with_a_subscript_or_arithmetic_on_a_name_in_the_else_are_reported() {
    let source = in_function(["return 1", "return 2", "return 3", "return table[x]"]);
    let expected = text(
        r#"
def f(x):
    return {
        3: lambda: 3,
        2: lambda: 2,
        1: lambda: 1,
    }.get(x, lambda: table[x])()
"#,
    );
    assert_rewrites(&source, &expected);

    let source = in_function(["return 1", "return 2", "return 3", "return x + 1"]);
    let expected = text(
        r#"
def f(x):
    return {
        3: lambda: 3,
        2: lambda: 2,
        1: lambda: 1,
    }.get(x, lambda: x + 1)()
"#,
    );
    assert_rewrites(&source, &expected);
}

#[test]
fn literal_arms_with_a_name_an_attribute_or_none_in_the_else_are_not_reported() {
    for last in [
        "d",
        "d.y",
        "None",
        "Color.RED",
        "-d",
        "not 1",
        "1 + 2",
        "f\"{d}\"",
    ] {
        assert_not_reported(&in_function([
            "return 1",
            "return \"two\"",
            "return b\"3\"",
            &format!("return {last}"),
        ]));
    }
}

#[test]
fn two_literal_keys_with_literal_returns_are_reported_because_sim116_needs_three() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        return "a"
    elif x == 2:
        return "b"
    else:
        return "c"
"#,
    );
    let expected = text(
        r#"
def f(x):
    return {
        2: lambda: "b",
        1: lambda: "a",
    }.get(x, lambda: "c")()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn two_keys_with_names_and_an_attribute_as_returns_are_reported() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        return a
    elif x == 2:
        return b.c
    else:
        return None
"#,
    );
    let expected = text(
        r#"
def f(x):
    return {
        2: lambda: b.c,
        1: lambda: a,
    }.get(x, lambda: None)()
"#,
    );

    assert_rewrites(&source, &expected);
}

#[test]
fn three_literal_keys_with_literal_returns_stay_unreported() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        return "a"
    elif x == 2:
        return "b"
    elif x == 3:
        return "c"
    else:
        return "d"
"#,
    );
    assert_not_reported(&source);
}

#[test]
fn arms_that_return_names_and_attributes_only_are_not_reported() {
    assert_not_reported(&in_function([
        "return a",
        "return b.c",
        "return d",
        "return e",
    ]));
    assert_not_reported(&in_function([
        "return a",
        "return b",
        "return c",
        "return None",
    ]));
    assert_not_reported(&in_function([
        "return 1", "return x", "return 3", "return 4",
    ]));
    assert_not_reported(&in_function([
        "return (a, b)",
        "return [c, 1]",
        "return {\"k\": d}",
        "return e",
    ]));
}

#[test]
fn literal_returns_that_sim116_does_not_handle_are_reported() {
    let sources = [
        // `in` arms
        "def f(x):\n    if x in (1, 2):\n        return 1\n    elif x in (3, 4):\n        return 2\n    elif x in (5, 6):\n        return 3\n    else:\n        return 4\n",
        // `or` arms
        "def f(x):\n    if x == 1 or x == 2:\n        return 1\n    elif x == 3 or x == 4:\n        return 2\n    elif x == 5:\n        return 3\n    else:\n        return 4\n",
        // an attribute subject
        "def f(x):\n    if x.kind == 1:\n        return 1\n    elif x.kind == 2:\n        return 2\n    elif x.kind == 3:\n        return 3\n    else:\n        return 4\n",
        // dotted-name keys
        "def f(x):\n    if x == Color.RED:\n        return 1\n    elif x == Color.GREEN:\n        return 2\n    elif x == Color.BLUE:\n        return 3\n    else:\n        return 4\n",
        // literals compared first
        "def f(x):\n    if 1 == x:\n        return 1\n    elif 2 == x:\n        return 2\n    elif 3 == x:\n        return 3\n    else:\n        return 4\n",
    ];
    for source in sources {
        for version in DISPATCH_VERSIONS {
            assert_eq!(knr001(version, source).len(), 1, "{version:?}: {source}");
            let result = fix_at(version, source, true);
            assert_eq!(result.fixed, 1, "{version:?}: {source}");
            assert!(result.source.contains("}.get("), "{version:?}");
        }
    }
}

#[test]
fn one_arm_that_is_not_free_of_effects_makes_the_chain_reportable() {
    for bodies in [
        ["return a()", "return 2", "return 3", "return 4"],
        ["return 1", "return b()", "return 3", "return 4"],
        ["return 1", "return 2", "return c()", "return 4"],
        ["return 1", "return 2", "return 3", "return d()"],
        ["return 1", "return t[x]", "return 3", "return 4"],
        ["return 1", "return 2", "return x + 1", "return 4"],
    ] {
        let source = in_function(bodies);
        for version in DISPATCH_VERSIONS {
            assert_eq!(knr001(version, &source).len(), 1, "{version:?}: {source}");
        }
    }
}

// Bodies that behave differently inside a lambda

#[test]
fn a_yield_in_a_body_is_not_reported() {
    assert_not_reported(&in_function(["a()", "yield b()", "c()", "d()"]));
    assert_not_reported(&in_function(["a()", "b()", "c()", "yield from d()"]));
    assert_not_reported(&in_function(["a()", "b()", "c(); yield", "d()"]));
    assert_not_reported(&in_function([
        "return a()",
        "return (yield)",
        "return c()",
        "return d()",
    ]));
    assert_not_reported(&in_function([
        "return a()",
        "return b()",
        "return [(yield)]",
        "return d()",
    ]));
}

#[test]
fn an_await_in_a_body_is_not_reported() {
    let source = chain_in("async def f(x):", ["a()", "await b()", "c()", "d()"]);
    assert_not_reported(&source);
    let source = chain_in(
        "async def f(x):",
        ["return a()", "return b()", "return c()", "return await d()"],
    );
    assert_not_reported(&source);
    let source = chain_in(
        "async def f(x):",
        [
            "return a()",
            "return g(await b())",
            "return c()",
            "return d()",
        ],
    );
    assert_not_reported(&source);
}

#[test]
fn a_walrus_in_a_body_is_not_reported() {
    assert_not_reported(&in_function(["a()", "(y := b())", "c()", "d()"]));
    assert_not_reported(&in_function([
        "return a()",
        "return b()",
        "return (y := c())",
        "return d()",
    ]));
    assert_not_reported(&in_function([
        "return a()",
        "return g([y := 1])",
        "return c()",
        "return d()",
    ]));
}

#[test]
fn a_zero_argument_super_in_a_body_is_not_reported() {
    let source = text(
        r#"
class Child(Base):
    def run(self, x):
        if x == 1:
            return super().run(1)
        elif x == 2:
            return super().run(2)
        elif x == 3:
            return super().run(3)
        else:
            return super().run(0)
"#,
    );
    assert_not_reported(&source);
    let source = text(
        r#"
class Child(Base):
    def run(self, x):
        if x == 1:
            return a()
        elif x == 2:
            return b()
        elif x == 3:
            return c()
        else:
            return g(super())
"#,
    );
    assert_not_reported(&source);
}

#[test]
fn a_no_argument_locals_vars_or_dir_in_a_body_is_not_reported() {
    for call in ["locals()", "vars()", "dir()"] {
        assert_not_reported(&in_function([
            "return a()",
            &format!("return g({call})"),
            "return c()",
            "return d()",
        ]));
        assert_not_reported(&in_function([
            "return a()",
            "return b()",
            "return c()",
            &format!("return {call}"),
        ]));
        assert_not_reported(&in_function([&format!("g({call})"), "b()", "c()", "d()"]));
    }
}

#[test]
fn eval_and_exec_in_a_body_are_not_reported() {
    assert_not_reported(&in_function([
        "return a()",
        "return eval(\"x\")",
        "return c()",
        "return d()",
    ]));
    assert_not_reported(&in_function(["a()", "b()", "exec(\"y = 1\")", "d()"]));
    assert_not_reported(&in_function([
        "a()",
        "b()",
        "c()",
        "g(eval(\"1\"), exec(\"2\"))",
    ]));
}

// A chain in a class body

#[test]
fn a_chain_directly_in_a_class_body_is_not_reported() {
    let source = text(
        r#"
class Local:
    if flag == 1:
        a()
    elif flag == 2:
        b()
    elif flag == 3:
        c()
"#,
    );
    assert_not_reported(&source);
}

#[test]
fn a_chain_in_an_if_a_for_or_a_try_of_a_class_body_is_not_reported() {
    let in_if = text(
        r#"
class Local:
    if ready:
        if flag == 1:
            a()
        elif flag == 2:
            b()
        elif flag == 3:
            c()
"#,
    );
    let in_for = text(
        r#"
class Local:
    for name in names:
        if flag == 1:
            a()
        elif flag == 2:
            b()
        elif flag == 3:
            c()
"#,
    );
    let in_try = text(
        r#"
class Local:
    try:
        if flag == 1:
            a()
        elif flag == 2:
            b()
        elif flag == 3:
            c()
    except Exception:
        pass
"#,
    );
    let in_with = text(
        r#"
class Local:
    with ctx:
        if flag == 1:
            a()
        elif flag == 2:
            b()
        elif flag == 3:
            c()
"#,
    );
    let in_else = text(
        r#"
class Local:
    if ready:
        pass
    else:
        if flag == 1:
            a()
        elif flag == 2:
            b()
        elif flag == 3:
            c()
"#,
    );
    for source in [in_if, in_for, in_try, in_with, in_else] {
        assert_not_reported(&source);
    }
}

#[test]
fn a_chain_in_a_function_in_a_class_in_a_function_is_reported() {
    let source = text(
        r#"
class Outer:
    def method(self, x):
        if x == 1:
            a()
        elif x == 2:
            b()
        elif x == 3:
            c()
"#,
    );
    for version in DISPATCH_VERSIONS {
        assert_eq!(knr001(version, &source).len(), 1, "{version:?}");
    }
}

// Bare names and arithmetic as compared values keep the bail-outs of KNR001 on every target

/// The chain is not reported on any target: a bare name is a capture pattern, and arithmetic is
/// not a supported condition.
fn assert_never_reported(source: &str) {
    for version in [
        PythonVersion::PY38,
        PythonVersion::PY39,
        PythonVersion::PY310,
    ] {
        let diagnostics = knr001(version, source);
        assert!(
            diagnostics.is_empty(),
            "{version:?}: not reported, got {diagnostics:?} for:\n{source}"
        );
    }
    for version in DISPATCH_VERSIONS {
        let result = fix_at(version, source, true);
        assert_eq!(result.fixed, 0, "{version:?}");
        assert_eq!(result.source, source, "{version:?}");
    }
}

#[test]
fn a_bare_name_as_a_compared_value_is_not_reported() {
    assert_never_reported(&expression_chain(&["x == 1", "x == item", "x == 3"]));
    assert_never_reported(&expression_chain(&["x == item", "x == 2", "x == 3"]));
    assert_never_reported(&expression_chain(&["x in (1, item)", "x == 2", "x == 3"]));
    assert_never_reported(&in_loop(["a()", "b()", "c()", "d()"]).replace("x == 2", "x == item"));
}

#[test]
fn arithmetic_as_a_compared_value_is_not_reported() {
    assert_never_reported(&expression_chain(&["x == 1", "x == item + 1", "x == 3"]));
    assert_never_reported(&expression_chain(&["x + 1 == 1", "x == 2", "x == 3"]));
}

#[test]
fn arithmetic_as_a_compared_value_after_two_arms_is_a_partial_chain_from_python_3_10() {
    let source = expression_chain(&["x == 1", "x == 2", "x == LIMIT * 2"]);
    for version in DISPATCH_VERSIONS {
        assert!(knr001(version, &source).is_empty(), "{version:?}");
        let result = fix_at(version, &source, true);
        assert_eq!(result.fixed, 0, "{version:?}");
        assert_eq!(result.source, source, "{version:?}");
    }
    let diagnostics = knr001(PythonVersion::PY310, &source);
    let [diagnostic] = &diagnostics[..] else {
        panic!("one diagnostic is expected on 3.10, got {diagnostics:?}");
    };
    assert_eq!(diagnostic.message, match_message("x"));
    let fix = diagnostic.fix.as_ref().expect("a fix is expected");
    assert_eq!(fix.applicability(), Applicability::Safe);
    let result = fix_at(PythonVersion::PY310, &source, false);
    assert_eq!(result.fixed, 1);
    assert_eq!(
        result.source,
        text(
            r#"
match x:
    case 1:
        arm0()
    case 2:
        arm1()
    case _:
        if x == LIMIT * 2:
            arm2()
        else:
            other()
"#
        )
    );
}

// Arms that compare with `is`

#[test]
fn an_is_none_arm_is_not_reported() {
    assert_not_reported(&expression_chain(&["x == 1", "x is None", "x == 2"]));
    assert_not_reported(&expression_chain(&["x is None", "x == 1", "x == 2"]));
    assert_not_reported(&expression_chain(&["x == 1", "x == 2", "x is None"]));
}

#[test]
fn an_is_true_or_is_false_arm_is_not_reported() {
    assert_not_reported(&expression_chain(&["x == 1", "x is True", "x == 2"]));
    assert_not_reported(&expression_chain(&["x == 1", "x is False", "x == 2"]));
    assert_not_reported(&expression_chain(&["x is True", "x is False", "x == 2"]));
    assert_not_reported(&expression_chain(&[
        "x == 1 or x is None",
        "x == 2",
        "x == 3",
    ]));
}

// Keys that are equal as dict keys, or that no dict key can be

#[test]
fn keys_that_are_equal_as_dict_keys_are_not_reported() {
    for conditions in [
        ["x == 1", "x == 1.0", "x == 2"],
        ["x == 1.0", "x == 1", "x == 2"],
        ["x == 0", "x == 0.0", "x == 2"],
        ["x == 0", "x == -0.0", "x == 2"],
        ["x == 0.0", "x == -0.0", "x == 2"],
        ["x in (1, 1.0)", "x == 2", "x == 3"],
        ["x == 1 or x == 1.0", "x == 2", "x == 3"],
        ["x in (1, 2)", "x in (3, 2.0)", "x == 4"],
        ["x == 10", "x == 1e1", "x == 2"],
        ["x == 16", "x == 0x10", "x == 2"],
        ["x in (1, True)", "x == 2", "x == 3"],
        ["x in (0, False)", "x == 2", "x == 3"],
    ] {
        assert_not_reported(&expression_chain(&conditions));
        let returns = format!("def f(x):\n{}", indent_chain_as_returns(&conditions));
        assert_not_reported(&returns);
    }
}

/// An `if`/`elif`/`else` chain of returns of calls, inside a function body.
fn indent_chain_as_returns(conditions: &[&str]) -> String {
    let mut source = String::new();
    for (index, condition) in conditions.iter().enumerate() {
        let keyword = if index == 0 { "if" } else { "elif" };
        source.push_str(&format!(
            "    {keyword} {condition}:\n        return arm{index}()\n"
        ));
    }
    source.push_str("    else:\n        return other()\n");
    source
}

#[test]
fn keys_that_differ_as_dict_keys_are_reported() {
    for conditions in [
        ["x == 1", "x == \"1\"", "x == b\"1\""],
        ["x == 1", "x == 1.5", "x == 2"],
        ["x == 0", "x == 0.5", "x == 1"],
        ["x == \"a\"", "x == b\"a\"", "x == 1"],
    ] {
        let source = expression_chain(&conditions);
        for version in DISPATCH_VERSIONS {
            assert_eq!(knr001(version, &source).len(), 1, "{version:?}: {source}");
        }
    }
}

#[test]
fn an_infinite_float_key_is_not_reported() {
    assert_not_reported(&expression_chain(&["x == 1e999", "x == 1", "x == 2"]));
    assert_not_reported(&expression_chain(&["x == 1", "x == -1e999", "x == 2"]));
    assert_not_reported(&expression_chain(&["x in (1, 1e999)", "x == 2", "x == 3"]));
}

#[test]
fn a_complex_key_is_not_reported() {
    assert_not_reported(&expression_chain(&["x == 1j", "x == 1", "x == 2"]));
    assert_not_reported(&expression_chain(&["x == 1", "x == 2.5j", "x == 2"]));
    assert_not_reported(&expression_chain(&["x in (1, 3j)", "x == 2", "x == 3"]));
}

// Comments

#[test]
fn a_comment_anywhere_in_the_chain_is_not_reported() {
    let cases = [
        // After the colon of the first header
        "if x == 1:  # one\n    a()\nelif x == 2:\n    b()\nelif x == 3:\n    c()\n",
        // After the colon of an `elif` header
        "if x == 1:\n    a()\nelif x == 2:  # two\n    b()\nelif x == 3:\n    c()\n",
        // Between arms, on a line of its own
        "if x == 1:\n    a()\n# two\nelif x == 2:\n    b()\nelif x == 3:\n    c()\n",
        // In a body, above the statement
        "if x == 1:\n    a()\nelif x == 2:\n    # two\n    b()\nelif x == 3:\n    c()\n",
        // After a body statement
        "if x == 1:\n    a()\nelif x == 2:\n    b()  # two\nelif x == 3:\n    c()\n",
        // After the `else`
        "if x == 1:\n    a()\nelif x == 2:\n    b()\nelif x == 3:\n    c()\nelse:  # other\n    d()\n",
        // In the body of the else
        "if x == 1:\n    a()\nelif x == 2:\n    b()\nelif x == 3:\n    c()\nelse:\n    # other\n    d()\n",
        // Inside a condition
        "if x == 1 or (\n    x == 4  # four\n):\n    a()\nelif x == 2:\n    b()\nelif x == 3:\n    c()\n",
        // Inside a call of a body
        "if x == 1:\n    a(\n        1,  # one\n    )\nelif x == 2:\n    b()\nelif x == 3:\n    c()\n",
    ];
    for source in cases {
        assert_not_reported(source);
    }
}

#[test]
fn a_comment_in_a_chain_of_returns_is_not_reported() {
    let source = text(
        r#"
def f(x):
    if x == 1:
        return a()
    elif x == 2:  # two
        return b()
    elif x == 3:
        return c()
    else:
        return d()
"#,
    );
    assert_not_reported(&source);
}

// The reasons KNR001 reports a chain without a fix on 3.10: on 3.8 and 3.9 they mean not reported

#[test]
fn a_duplicate_value_is_not_reported() {
    assert_not_reported(&expression_chain(&["x == 1", "x == 2", "x == 1"]));
    assert_not_reported(&expression_chain(&["x in (1, 2)", "x == 3", "x == 2"]));
}

#[test]
fn an_equality_with_a_singleton_is_not_reported() {
    assert_not_reported(&expression_chain(&["x == None", "x == 1", "x == 2"]));
    assert_not_reported(&expression_chain(&["x == 1", "x == True", "x == 2"]));
    assert_not_reported(&expression_chain(&["None == x", "x == 1", "x == 2"]));
}

#[test]
fn a_singleton_in_a_membership_test_is_not_reported() {
    assert_not_reported(&expression_chain(&["x in (1, None)", "x == 2", "x == 3"]));
}

#[test]
fn a_membership_test_on_a_set_is_not_reported() {
    assert_not_reported(&expression_chain(&["x in {1, 2}", "x == 3", "x == 4"]));
}

#[test]
fn a_float_or_a_name_compared_first_is_not_reported() {
    assert_not_reported(&expression_chain(&["1.5 == x", "x == 1", "x == 2"]));
    assert_not_reported(&expression_chain(&["Color.RED == x", "x == 1", "x == 2"]));
    assert_not_reported(&expression_chain(&["x == 1", "x == 2", "1j == x"]));
}

#[test]
fn a_multi_line_string_in_a_body_is_not_reported() {
    let source =
        "if x == 1:\n    a(\"\"\"one\ntwo\"\"\")\nelif x == 2:\n    b()\nelif x == 3:\n    c()\n";
    assert_not_reported(source);
}

#[test]
fn a_line_continuation_in_a_body_is_not_reported() {
    let source =
        "if x == 1:\n    a(1, \\\n      2)\nelif x == 2:\n    b()\nelif x == 3:\n    c()\n";
    assert_not_reported(source);
}

#[test]
fn a_body_on_the_header_line_is_not_reported() {
    let source = "if x == 1: a()\nelif x == 2:\n    b()\nelif x == 3:\n    c()\n";
    assert_not_reported(source);
}

// The fixture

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
                "{}:{}-{}:{} {} {}\n",
                start.row, start.column, end.row, end.column, code, diagnostic.message
            )
        })
        .collect()
}

fn fixture_diagnostics() -> Vec<Diagnostic> {
    knr001(PythonVersion::PY39, FIXTURE)
}

fn fix_fixture(source: &str) -> FixResult {
    fix_at(PythonVersion::PY39, source, true)
}

fn top_level_def_names(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| {
            line.strip_prefix("def ")
                .or_else(|| line.strip_prefix("async def "))
        })
        .filter_map(|rest| rest.split('(').next())
        .collect()
}

#[test]
fn the_fixture_reports_exactly_the_chains_marked_expect() {
    let expected: BTreeSet<usize> = FIXTURE
        .lines()
        .enumerate()
        .filter(|(_, line)| line.trim() == "# expect: KNR001")
        .map(|(index, _)| index + 2)
        .collect();
    assert!(!expected.is_empty());
    let map = SourceMap::new(FIXTURE);
    let diagnostics = fixture_diagnostics();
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
        if line == "# expect: KNR001" || line.starts_with("# ok:") {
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
fn the_fixture_has_reported_and_unreported_cases() {
    let expect = FIXTURE
        .lines()
        .filter(|line| line.trim() == "# expect: KNR001")
        .count();
    let ok = FIXTURE
        .lines()
        .filter(|line| line.trim().starts_with("# ok:"))
        .count();
    assert!(expect >= 25, "{expect} reported cases");
    assert!(ok >= 50, "{ok} unreported cases");
}

#[test]
fn every_diagnostic_of_the_fixture_is_an_unsafe_dict_dispatch() {
    let diagnostics = fixture_diagnostics();
    assert!(!diagnostics.is_empty());
    for diagnostic in &diagnostics {
        assert!(
            diagnostic.message.ends_with("to a dict dispatch"),
            "got {}",
            diagnostic.message
        );
        let fix = diagnostic.fix.as_ref().expect("every report has a fix");
        assert_eq!(fix.applicability(), Applicability::Unsafe);
        assert_eq!(fix.edits().len(), 1);
    }
}

#[test]
fn the_fixture_diagnostics_match_the_snapshot() {
    let diagnostics = fixture_diagnostics();
    assert_snapshot!(render(FIXTURE, &diagnostics));
}

#[test]
fn the_fixture_has_the_same_diagnostics_on_3_8_and_3_9() {
    let on_38 = knr001(PythonVersion::PY38, FIXTURE);
    assert_eq!(
        render(FIXTURE, &on_38),
        render(FIXTURE, &fixture_diagnostics())
    );
    assert!(!on_38.is_empty());
}

#[test]
fn a_plain_fix_leaves_the_fixture_unchanged() {
    let result = fix_at(PythonVersion::PY39, FIXTURE, false);
    assert_eq!(result.fixed, 0);
    assert_eq!(result.source, FIXTURE);
}

#[test]
fn the_fixed_fixture_matches_its_snapshot() {
    let result = fix_fixture(FIXTURE);
    assert_snapshot!(result.source);
}

#[test]
fn the_fixed_fixture_parses() {
    let result = fix_fixture(FIXTURE);
    assert!(result.fixed > 0);
    assert_eq!(result.introduced_syntax_error, None);
    if let Err(error) = parse_module(&result.source) {
        panic!("the fixed fixture does not parse: {error}");
    }
}

#[test]
fn fixing_the_fixed_fixture_changes_nothing() {
    let first = fix_fixture(FIXTURE);
    assert!(first.fixed > 0);

    let second = fix_fixture(&first.source);

    assert_eq!(second.fixed, 0);
    assert_eq!(second.source, first.source);
    assert_eq!(second.introduced_syntax_error, None);
}

#[test]
fn the_fixed_fixture_has_no_report_left() {
    let result = fix_fixture(FIXTURE);
    assert!(result.fixed > 0);
    assert!(
        knr001(PythonVersion::PY39, &result.source).is_empty(),
        "reports left in the fixed fixture"
    );
}

#[test]
fn every_top_level_function_is_still_there_in_the_same_order() {
    let result = fix_fixture(FIXTURE);
    assert!(result.fixed > 0);

    let before = top_level_def_names(FIXTURE);
    assert!(!before.is_empty());
    assert_eq!(top_level_def_names(&result.source), before);
}

#[test]
fn a_fixture_with_crlf_line_endings_is_fixed_to_crlf_only() {
    let crlf = FIXTURE.replace('\n', "\r\n");

    let result = fix_fixture(&crlf);

    assert!(result.fixed > 0);
    assert_eq!(result.introduced_syntax_error, None);
    assert!(
        !result.source.replace("\r\n", "").contains('\n'),
        "a bare line feed is left in the fixed output"
    );
    assert!(result.source.contains("}.get("));
    if let Err(error) = parse_module(&result.source) {
        panic!("the fixed CRLF fixture does not parse: {error}");
    }
}

#[test]
fn the_fixture_on_3_10_reports_with_the_match_message() {
    let diagnostics = knr001(PythonVersion::PY310, FIXTURE);
    assert!(!diagnostics.is_empty());
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message == match_message("status")),
        "3.10 keeps the `match` message"
    );
    assert!(
        diagnostics
            .iter()
            .all(|d| !d.message.contains("dict dispatch")),
        "no dispatch on 3.10"
    );
}
