//! The part of an `if`/`elif` chain to `match` rewrite that does not depend on what the chain
//! compares: the rules that report such a chain (KNR001 for literals, KNR002 for `isinstance`
//! checks) share it.
//!
//! A rule decides which conditions it accepts and what `case` pattern each comparison becomes
//! (a [`CasePattern`] per comparison). [`arms`] then finds the header and body of every arm and the
//! first text problem that makes the rewrite inexact ([`TextBailOut`]), and [`match_fix`] builds
//! the one edit that replaces the statement with a `match` (see [`fix`] for the text itself). A
//! chain whose first arms fit and a later one does not is converted in part: `case` arms for the
//! prefix, then `case _:` holding the rest of the chain as an `if`/`elif`/`else`.
//! [`dispatch_fix`] builds the other rewrite, a dict dispatch for a target below Python 3.10 (see
//! [`dispatch`]).
//! What makes a chain equivalent to its `match` is the rule's business, not this module's: it
//! only decides whether the text can be rewritten exactly.

use knar_diagnostics::{Applicability, Edit, Fix};
use knar_python::ast::{BoolOp, Expr, StmtIf};
use knar_python::text_size::{Ranged, TextRange, TextSize};
use knar_python::trivia::{CommentRanges, SimpleTokenKind, SimpleTokenizer};

use crate::rules::isinstance_chain::ModuleBindings;

mod dispatch;
mod fix;
#[cfg(test)]
mod tests;

pub(crate) use dispatch::{Dispatch, DispatchArm, dispatch_fix};
pub(crate) use fix::{bodies, match_text};

/// One `if`, `elif` or `else` of a chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Arm {
    /// From the `if`/`elif`/`else` keyword to the end of its colon (colon included).
    pub header: TextRange,
    /// Source order; `x in (1, 2)` and `x == 1 or x == 2` give two each. Empty for an `else`,
    /// which becomes `case _:`.
    pub patterns: Vec<CasePattern>,
    /// From the start of the first body statement to the end of the last.
    pub body: TextRange,
}

/// A compared value, as the `case` pattern that would replace the comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CasePattern {
    /// The source range of the compared value: `200`, `-2.5`, `"a"`, `Color.RED`, `None`. Its
    /// text is sliced verbatim into the case, unless `canonical` is set.
    pub range: TextRange,
    /// The text of the pattern in the case when it is not the source slice: the dotted name of a
    /// [`PatternKind::Value`] without the parentheses or blanks the source may hold (`(C).A` is
    /// `C.A`), or the `C()` of a [`PatternKind::Class`].
    pub canonical: Option<String>,
    /// How the pattern matches.
    pub kind: PatternKind,
}

/// How a [`CasePattern`] compares with the subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PatternKind {
    /// A number, string or bytes literal: matched with `==`.
    Literal,
    /// A dotted name such as `Color.RED`: matched with `==`.
    Value,
    /// `None`, `True` or `False`: matched with `is`.
    Singleton,
    /// A class pattern without arguments such as `int()`: matched with `isinstance`.
    Class,
}

/// The reasons the text of a chain cannot be rewritten exactly, in the order [`arms`] reports
/// them when several apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextBailOut {
    /// A comment between an if/elif/else keyword and its colon would be lost.
    CommentInHeader,
    /// A string, bytes, f-string or t-string literal in a body spans lines: indenting the body
    /// would change its value.
    MultiLineString,
    /// A backslash line continuation in a body.
    LineContinuation,
    /// An arm's first body statement is on the line of its header colon.
    BodyOnHeaderLine,
}

/// The `if` and `elif` conditions of the chain headed by `stmt`, in source order (`else` has
/// none).
pub(crate) fn conditions(stmt: &StmtIf) -> Vec<&Expr> {
    std::iter::once(&*stmt.test)
        .chain(
            stmt.elif_else_clauses
                .iter()
                .filter_map(|clause| clause.test.as_ref()),
        )
        .collect()
}

/// Pushes the operands of `expr` to `out`, flattening any nesting of `or` in source order; an
/// expression that is not an `or` is its own only operand.
pub(crate) fn flatten_or<'a>(expr: &'a Expr, out: &mut Vec<&'a Expr>) {
    match expr {
        Expr::BoolOp(bool_op) if bool_op.op == BoolOp::Or => {
            for value in &bool_op.values {
                flatten_or(value, out);
            }
        }
        _ => out.push(expr),
    }
}

/// `a`, `a.b`, `a.b.c` as canonical text (no parentheses, no blanks); `None` for anything else.
pub(crate) fn dotted_text(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(name) => Some(name.id.to_string()),
        Expr::Attribute(attribute) => {
            let root = dotted_text(&attribute.value)?;
            Some(format!("{root}.{}", attribute.attr))
        }
        _ => None,
    }
}

/// How far the shape of the subject of a chain can be trusted: `match` reads the subject once
/// where the chain reads it in every arm, which is the same only when the read is a plain lookup
/// with a stable value.
///
/// `Safe` for a plain name, and for `M.a`: exactly one attribute of a name `M` that every binding
/// of the module binds with a plain `import` (no other binding anywhere, no star import, no
/// `global M`, no `del M`), because a module attribute is a lookup in the module's `__dict__`.
/// `Unsafe` for every other attribute chain (`self.kind` may be a property, `sys.flags.optimize`
/// reads from an object of unknown type) and for an attribute of a name that is never imported.
/// `subject` is canonical dotted text, as [`dotted_text`] gives it. The caller combines the result
/// with the verdict of its own arms: the weakest wins.
pub(crate) fn subject_applicability(subject: &str, bindings: &ModuleBindings) -> Applicability {
    match subject.split_once('.') {
        None => Applicability::Safe,
        Some((module, attribute))
            if !attribute.contains('.') && bindings.is_only_imported(module) =>
        {
            Applicability::Safe
        }
        Some(_) => Applicability::Unsafe,
    }
}

/// Assembles the arms of the chain headed by `stmt`, given one pattern list per `if`/`elif`
/// condition in source order (the `else` arm gets none), and the first text bail-out found.
///
/// With fewer pattern lists than the chain has conditions, only that prefix of the chain becomes
/// `case` arms and the rest stays an `if`/`elif`/`else` (see [`match_text`]): the result holds the
/// arms of the prefix only. A comment in a header is a bail-out only in the prefix, because the
/// header of the rest is kept; the checks on bodies (multi-line strings, line continuations, a body
/// on the header line) cover every clause, and the conditions of the rest too.
///
/// `None` when a header cannot be found, a body is empty, or `patterns` is empty.
pub(crate) fn arms(
    stmt: &StmtIf,
    patterns: Vec<Vec<CasePattern>>,
    source: &str,
    comment_ranges: &CommentRanges,
) -> Option<(Vec<Arm>, Option<TextBailOut>)> {
    let prefix_len = if patterns.len() < conditions(stmt).len() {
        patterns.len()
    } else {
        usize::MAX
    };
    let mut patterns = patterns.into_iter();

    let first_arm = (stmt.range.start(), Some(&*stmt.test), &stmt.body[..]);
    let later_arms = stmt
        .elif_else_clauses
        .iter()
        .map(|clause| (clause.range.start(), clause.test.as_ref(), &clause.body[..]));

    let mut arms = Vec::new();
    let mut comment_in_header = false;
    let mut multi_line_string = false;
    let mut line_continuation = false;
    let mut body_on_header = false;
    for (index, (keyword_start, test, body)) in
        std::iter::once(first_arm).chain(later_arms).enumerate()
    {
        let in_prefix = index < prefix_len;
        let (header, colon_start) = header(keyword_start, test, source)?;
        let patterns = match test {
            Some(_) if in_prefix => patterns.next()?,
            _ => Vec::new(),
        };
        multi_line_string |= fix::has_multi_line_string(body, source);
        let arm = Arm {
            header,
            patterns,
            body: TextRange::new(body.first()?.start(), body.last()?.end()),
        };
        if in_prefix {
            comment_in_header |=
                comment_ranges.intersects(TextRange::new(keyword_start, colon_start));
            line_continuation |= fix::has_line_continuation(arm.body, source, comment_ranges);
        } else {
            if let Some(test) = test {
                multi_line_string |= fix::has_multi_line_string_in_expr(test, source);
            }
            let kept = TextRange::new(arm.header.start(), arm.body.end());
            line_continuation |= fix::has_line_continuation(kept, source, comment_ranges);
        }
        body_on_header |= fix::body_on_header_line(&arm, source);
        if in_prefix {
            arms.push(arm);
        }
    }
    if arms.is_empty() {
        return None;
    }

    let bail_out = if comment_in_header {
        Some(TextBailOut::CommentInHeader)
    } else if multi_line_string {
        Some(TextBailOut::MultiLineString)
    } else if line_continuation {
        Some(TextBailOut::LineContinuation)
    } else if body_on_header {
        Some(TextBailOut::BodyOnHeaderLine)
    } else {
        None
    };
    Some((arms, bail_out))
}

/// The fix that replaces `stmt` with the `match` on `subject` built from `arms`: one edit over the
/// whole statement, with the given applicability. When `arms` hold only a prefix of the chain, the
/// rest of it stays under a final `case _:`. `None` when [`match_text`] finds the rewrite not
/// exact.
pub(crate) fn match_fix(
    stmt: &StmtIf,
    subject: &str,
    arms: &[Arm],
    applicability: Applicability,
    source: &str,
    comment_ranges: &CommentRanges,
) -> Option<Fix> {
    let text = match_text(stmt, subject, arms, source, comment_ranges)?;
    let edit = Edit::replacement(text, stmt.range());
    let fix = Fix::new(vec![edit], applicability).ok()?;
    Some(fix.with_message("Convert to `match`"))
}

/// The header of an arm: its keyword to its colon (included), and the offset of the colon.
/// The colon is found with the tokenizer, so a `:` in a string or a lambda never fools it.
fn header(
    keyword_start: TextSize,
    test: Option<&Expr>,
    source: &str,
) -> Option<(TextRange, TextSize)> {
    let search_from = match test {
        Some(test) => test.end(),
        None => keyword_start + TextSize::of("else"),
    };
    for token in SimpleTokenizer::starts_at(search_from, source).skip_trivia() {
        match token.kind() {
            SimpleTokenKind::RParen => {}
            SimpleTokenKind::Colon => {
                return Some((TextRange::new(keyword_start, token.end()), token.start()));
            }
            _ => return None,
        }
    }
    None
}
