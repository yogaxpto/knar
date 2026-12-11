//! Tests of the shared text builder of the `if`/`elif` chain to `match` rewrite, for a chain that
//! is converted in part: the first arms become `case` arms and the rest of the chain stays an
//! `if`/`elif`/`else` inside a final `case _:`. The tests build the `case` patterns of the
//! prefix themselves (the right operand of each comparison) and call [`arms`], [`match_text`] and
//! [`match_fix`] directly.

use knar_diagnostics::Applicability;
use knar_python::ast::{Expr, Stmt, StmtIf};
use knar_python::parser::parse_module;
use knar_python::text_size::Ranged;
use knar_python::trivia::CommentRanges;

use super::PatternKind::Literal;
use super::{Arm, CasePattern, TextBailOut, arms, conditions, match_fix, match_text};

// Helpers

/// A test source written as a raw string that starts on the line after the opening quotes.
fn text(raw: &str) -> String {
    raw.strip_prefix('\n').unwrap_or(raw).to_string()
}

fn crlf(source: &str) -> String {
    source.replace('\n', "\r\n")
}

/// The first `if` of `body`, looking inside function bodies.
fn find_if(body: &[Stmt]) -> Option<&StmtIf> {
    body.iter().find_map(|stmt| match stmt {
        Stmt::If(stmt_if) => Some(stmt_if),
        Stmt::FunctionDef(function) => find_if(&function.body),
        _ => None,
    })
}

/// The pattern of each of the first `count` conditions of `stmt`: the right operand of the
/// comparison, as a literal.
fn prefix_patterns(stmt: &StmtIf, count: usize) -> Vec<Vec<CasePattern>> {
    conditions(stmt)
        .into_iter()
        .take(count)
        .map(|condition| {
            let Expr::Compare(compare) = condition else {
                panic!("the first {count} conditions of a test chain are comparisons");
            };
            vec![CasePattern {
                range: compare.operands[1].range(),
                canonical: None,
                kind: Literal,
            }]
        })
        .collect()
}

/// Runs `check` on the first `if` of `source` with the patterns of its first `count` conditions.
fn with_chain<T>(
    source: &str,
    count: usize,
    check: impl FnOnce(&StmtIf, Vec<Vec<CasePattern>>, &CommentRanges) -> T,
) -> T {
    let parsed = parse_module(source).expect("the test source is valid Python");
    let comment_ranges = CommentRanges::from(parsed.tokens());
    let stmt = find_if(&parsed.syntax().body).expect("the test source holds an `if` statement");
    let patterns = prefix_patterns(stmt, count);
    check(stmt, patterns, &comment_ranges)
}

/// The result of [`arms`] for the first `count` conditions of the chain in `source`.
fn arms_of(source: &str, count: usize) -> Option<(Vec<Arm>, Option<TextBailOut>)> {
    with_chain(source, count, |stmt, patterns, comment_ranges| {
        arms(stmt, patterns, source, comment_ranges)
    })
}

/// The bail-out [`arms`] reports for the first `count` conditions of the chain in `source`.
fn bail_out_of(source: &str, count: usize) -> Option<TextBailOut> {
    let (_, bail_out) = arms_of(source, count)
        .unwrap_or_else(|| panic!("arms for a prefix of {count} conditions in:\n{source}"));
    bail_out
}

/// `source` with its first `if` replaced by the `match` on `x` that converts the first `count`
/// arms, as [`match_text`] builds it; `None` when it finds the rewrite not exact. The result must
/// parse.
fn convert(source: &str, count: usize) -> Option<String> {
    let converted = with_chain(source, count, |stmt, patterns, comment_ranges| {
        let (arms, _) = arms(stmt, patterns, source, comment_ranges)
            .unwrap_or_else(|| panic!("arms for a prefix of {count} conditions in:\n{source}"));
        let text = match_text(stmt, "x", &arms, source, comment_ranges)?;
        let range = stmt.range();
        Some(format!(
            "{}{text}{}",
            &source[..usize::from(range.start())],
            &source[usize::from(range.end())..]
        ))
    })?;
    assert!(
        parse_module(&converted).is_ok(),
        "the converted source must parse:\n{converted}"
    );
    Some(converted)
}

fn assert_converted(source: &str, count: usize, expected: &str) {
    let converted = convert(source, count)
        .unwrap_or_else(|| panic!("a rewrite is expected for {count} arms of:\n{source}"));
    assert_eq!(converted, expected, "converted from:\n{source}");
}

// arms: the full chain, as before

#[test]
fn arms_of_a_full_chain_hold_every_arm_and_an_empty_else() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
else:
    c()
",
    );
    let (arms, bail_out) = arms_of(&source, 2).expect("arms of a full chain");
    assert_eq!(bail_out, None, "{source}");
    assert_eq!(arms.len(), 3, "{source}");
    assert_eq!(&source[arms[0].header], "if x == 1:");
    assert_eq!(&source[arms[1].header], "elif x == 2:");
    assert_eq!(&source[arms[2].header], "else:");
    assert!(arms[2].patterns.is_empty(), "the else has no patterns");
    assert_eq!(&source[arms[2].body], "c()");
}

#[test]
fn match_text_of_a_full_chain_has_no_wildcard_beyond_its_else() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
",
    );
    assert_converted(
        &source,
        2,
        &text(
            "
match x:
    case 1:
        a()
    case 2:
        b()
",
        ),
    );
}

// arms: a prefix of the chain

#[test]
fn a_prefix_gets_only_its_own_arms() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif y:
    c()
else:
    d()
",
    );
    let (arms, bail_out) = arms_of(&source, 2).expect("arms of a prefix of two conditions");
    assert_eq!(bail_out, None, "{source}");
    assert_eq!(arms.len(), 2, "no arm for the remainder of:\n{source}");
    assert_eq!(&source[arms[0].header], "if x == 1:");
    assert_eq!(&source[arms[0].body], "a()");
    assert_eq!(&source[arms[1].header], "elif x == 2:");
    assert_eq!(&source[arms[1].body], "b()");
    assert_eq!(arms[0].patterns.len(), 1);
    assert_eq!(&source[arms[1].patterns[0].range], "2");
}

#[test]
fn a_prefix_of_one_condition_gets_one_arm() {
    let source = text(
        "
if x == 1:
    a()
elif y:
    b()
",
    );
    let (arms, bail_out) = arms_of(&source, 1).expect("arms of a prefix of one condition");
    assert_eq!(bail_out, None, "{source}");
    assert_eq!(arms.len(), 1, "{source}");
    assert_eq!(&source[arms[0].header], "if x == 1:");
}

#[test]
fn a_prefix_that_stops_before_the_else_has_no_else_arm() {
    let source = text(
        "
if x == 1:
    a()
elif y:
    b()
elif z:
    c()
else:
    d()
",
    );
    let (arms, _) = arms_of(&source, 1).expect("arms of a prefix of one condition");
    assert_eq!(arms.len(), 1, "{source}");
    assert!(
        arms.iter().all(|arm| !arm.patterns.is_empty()),
        "no arm of the prefix is a wildcard:\n{source}"
    );
}

#[test]
fn a_comment_in_a_prefix_header_is_a_bail_out() {
    let source = text(
        "
if x == 1:
    a()
elif (x == 2  # why
      ):
    b()
elif y:
    c()
",
    );
    assert_eq!(
        bail_out_of(&source, 2),
        Some(TextBailOut::CommentInHeader),
        "{source}"
    );
}

#[test]
fn a_comment_after_a_remainder_header_colon_is_kept() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif y:  # why
    c()
else:
    d()
",
    );
    assert_eq!(bail_out_of(&source, 2), None, "{source}");
}

#[test]
fn a_comment_inside_a_remainder_header_is_kept() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif (y  # c
      ):
    c()
else:
    d()
",
    );
    assert_eq!(bail_out_of(&source, 2), None, "{source}");
}

#[test]
fn a_comment_in_the_else_header_of_the_remainder_is_kept() {
    let source = text(
        "
if x == 1:
    a()
elif y:
    b()
else:  # last
    c()
",
    );
    assert_eq!(bail_out_of(&source, 1), None, "{source}");
}

#[test]
fn a_multi_line_string_in_a_remainder_body_is_a_bail_out() {
    let source = "if x == 1:\n    a()\nelif y:\n    b = \"\"\"p\nq\"\"\"\n";
    assert_eq!(
        bail_out_of(source, 1),
        Some(TextBailOut::MultiLineString),
        "{source}"
    );
}

#[test]
fn a_multi_line_string_in_a_remainder_condition_is_a_bail_out() {
    let source = "if x == 1:\n    a()\nelif f(\"\"\"p\nq\"\"\"):\n    b()\n";
    assert_eq!(
        bail_out_of(source, 1),
        Some(TextBailOut::MultiLineString),
        "{source}"
    );
}

#[test]
fn a_multi_line_string_in_the_remainder_else_body_is_a_bail_out() {
    let source = "if x == 1:\n    a()\nelif y:\n    b()\nelse:\n    c = '''p\nq'''\n";
    assert_eq!(
        bail_out_of(source, 1),
        Some(TextBailOut::MultiLineString),
        "{source}"
    );
}

#[test]
fn a_line_continuation_in_a_remainder_body_is_a_bail_out() {
    let source = "if x == 1:\n    a()\nelif y:\n    b = 1 + \\\n        2\n";
    assert_eq!(
        bail_out_of(source, 1),
        Some(TextBailOut::LineContinuation),
        "{source}"
    );
}

#[test]
fn a_line_continuation_in_a_remainder_condition_is_a_bail_out() {
    let source = "if x == 1:\n    a()\nelif y and \\\n        z:\n    b()\n";
    assert_eq!(
        bail_out_of(source, 1),
        Some(TextBailOut::LineContinuation),
        "{source}"
    );
}

#[test]
fn a_body_on_the_header_line_of_a_remainder_arm_is_a_bail_out() {
    let source = text(
        "
if x == 1:
    a()
elif y: b()
",
    );
    assert_eq!(
        bail_out_of(&source, 1),
        Some(TextBailOut::BodyOnHeaderLine),
        "{source}"
    );
}

#[test]
fn a_body_on_the_header_line_of_the_remainder_else_is_a_bail_out() {
    let source = text(
        "
if x == 1:
    a()
elif y:
    b()
else: c()
",
    );
    assert_eq!(
        bail_out_of(&source, 1),
        Some(TextBailOut::BodyOnHeaderLine),
        "{source}"
    );
}

#[test]
fn a_prefix_comment_in_a_header_wins_over_a_remainder_problem() {
    let source = "if (x == 1  # why\n):\n    a()\nelif y:\n    b = 1 + \\\n        2\n";
    assert_eq!(
        bail_out_of(source, 1),
        Some(TextBailOut::CommentInHeader),
        "{source}"
    );
}

// match_text: the wildcard arm with the rest of the chain

#[test]
fn the_remainder_becomes_a_nested_chain_under_a_wildcard() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif y:  # why
    c()
else:
    d()
",
    );
    assert_converted(
        &source,
        2,
        &text(
            "
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if y:  # why
            c()
        else:
            d()
",
        ),
    );
}

#[test]
fn a_remainder_of_one_arm_without_else() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif y:
    c()
",
    );
    assert_converted(
        &source,
        2,
        &text(
            "
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if y:
            c()
",
        ),
    );
}

#[test]
fn a_remainder_with_elifs_and_an_else_keeps_its_layout() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif y:
    c()
elif z:
    d()
else:
    e()
",
    );
    assert_converted(
        &source,
        2,
        &text(
            "
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if y:
            c()
        elif z:
            d()
        else:
            e()
",
        ),
    );
}

#[test]
fn a_prefix_of_one_arm_keeps_the_rest_under_the_wildcard() {
    let source = text(
        "
if x == 1:
    a()
elif y:
    b()
else:
    c()
",
    );
    assert_converted(
        &source,
        1,
        &text(
            "
match x:
    case 1:
        a()
    case _:
        if y:
            b()
        else:
            c()
",
        ),
    );
}

#[test]
fn a_chain_inside_a_function_is_indented_from_its_own_column() {
    let source = text(
        "
def f():
    if x == 1:
        a()
    elif x == 2:
        b()
    elif y:
        c()
    else:
        d()
    return 0
",
    );
    assert_converted(
        &source,
        2,
        &text(
            "
def f():
    match x:
        case 1:
            a()
        case 2:
            b()
        case _:
            if y:
                c()
            else:
                d()
    return 0
",
        ),
    );
}

#[test]
fn a_two_space_indent_unit_is_kept() {
    let source = text(
        "
if x == 1:
  a()
elif x == 2:
  b()
elif y:
  c()
else:
  d()
",
    );
    assert_converted(
        &source,
        2,
        &text(
            "
match x:
  case 1:
    a()
  case 2:
    b()
  case _:
    if y:
      c()
    else:
      d()
",
        ),
    );
}

#[test]
fn a_tab_indent_unit_is_kept() {
    let source = "if x == 1:\n\ta()\nelif x == 2:\n\tb()\nelif y:\n\tc()\nelse:\n\td()\n";
    assert_converted(
        source,
        2,
        "match x:\n\tcase 1:\n\t\ta()\n\tcase 2:\n\t\tb()\n\tcase _:\n\t\tif y:\n\t\t\tc()\n\t\telse:\n\t\t\td()\n",
    );
}

#[test]
fn a_parenthesised_multi_line_remainder_condition_is_reindented() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif (y and
      z):
    c()
else:
    d()
",
    );
    assert_converted(
        &source,
        2,
        &text(
            "
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if (y and
              z):
            c()
        else:
            d()
",
        ),
    );
}

#[test]
fn a_comment_inside_a_remainder_header_stays_in_place() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif (y  # c
      ):
    c()
",
    );
    assert_converted(
        &source,
        2,
        &text(
            "
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if (y  # c
              ):
            c()
",
        ),
    );
}

#[test]
fn a_remainder_with_nested_blocks_keeps_their_relative_indentation() {
    let source = text(
        "
if x == 1:
    a()
elif y:
    for i in z:
        if i:
            c(i)
        else:
            d(i)
    e()
else:
    while w:
        f()
",
    );
    assert_converted(
        &source,
        1,
        &text(
            "
match x:
    case 1:
        a()
    case _:
        if y:
            for i in z:
                if i:
                    c(i)
                else:
                    d(i)
            e()
        else:
            while w:
                f()
",
        ),
    );
}

#[test]
fn comments_in_the_remainder_are_kept() {
    let source = text(
        "
def f():
    if x == 1:
        a()
    elif x == 2:
        b()
    elif y:  # first
        # in the body
        c()
    # between
    else:  # last
        d()  # trailing
",
    );
    assert_converted(
        &source,
        2,
        &text(
            "
def f():
    match x:
        case 1:
            a()
        case 2:
            b()
        case _:
            if y:  # first
                # in the body
                c()
            # between
            else:  # last
                d()  # trailing
",
        ),
    );
}

#[test]
fn crlf_line_endings_are_kept_in_the_remainder() {
    let source = crlf(&text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif y:  # why
    c()
else:
    d()
",
    ));
    let expected = crlf(&text(
        "
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if y:  # why
            c()
        else:
            d()
",
    ));
    assert_converted(&source, 2, &expected);
}

// match_fix

#[test]
fn the_fix_of_a_prefix_is_one_edit_over_the_statement() {
    let source = text(
        "
if x == 1:
    a()
elif x == 2:
    b()
elif y:
    c()
",
    );
    let (edits, applicability) = with_chain(&source, 2, |stmt, patterns, comment_ranges| {
        let (arms, _) = arms(stmt, patterns, &source, comment_ranges).expect("arms of the prefix");
        let fix = match_fix(
            stmt,
            "x",
            &arms,
            Applicability::Unsafe,
            &source,
            comment_ranges,
        )
        .expect("a fix for a prefix of the chain");
        (fix.edits().to_vec(), fix.applicability())
    });
    assert_eq!(applicability, Applicability::Unsafe);
    assert_eq!(edits.len(), 1, "{source}");
    assert_eq!(
        edits[0].content,
        text(
            "
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        if y:
            c()
"
        )
        .trim_end_matches('\n'),
        "edit of:\n{source}"
    );
    assert_eq!(
        u32::from(edits[0].range.end()) as usize,
        source.trim_end().len(),
        "the edit covers the whole statement of:\n{source}"
    );
}
