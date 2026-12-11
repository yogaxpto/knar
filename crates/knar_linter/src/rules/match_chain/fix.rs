//! The text of the `match` statement that replaces a reported chain, and the body checks that
//! decide whether that rewrite is exact. Both rules that rewrite a chain share it.
//!
//! The rewrite slices every body out of the source and inserts one indent unit after the `if`'s
//! indentation on each of its lines, so it is only exact when that changes nothing but the
//! indentation: a multi-line string literal would change its value, which is why such a chain gets
//! no fix, and neither does a chain whose indentation a form feed resets or whose tabs and spaces
//! would not keep their relative depth.

use knar_python::ast::visitor::source_order::{
    SourceOrderVisitor, TraversalSignal, walk_f_string, walk_t_string,
};
use knar_python::ast::{
    AnyNodeRef, BytesLiteral, Expr, FString, Stmt, StmtIf, StringLiteral, TString,
};
use knar_python::source_file::find_newline;
use knar_python::text_size::{Ranged, TextRange, TextSize};
use knar_python::trivia::CommentRanges;

use super::{Arm, conditions};

/// The indent unit of a chain whose first body is on its header line, and so shows none.
const DEFAULT_UNIT: &str = "    ";

/// The width Python gives a tab when it measures an indentation.
const TAB_STOP: usize = 8;

/// The source of the `match` statement that replaces `stmt`, or `None` when the rewrite would not
/// be exact: a comment in a header, a multi-line string in a body, a pattern spanning lines, an
/// `if` that does not start its line, a body whose indentation does not extend the `if`'s, a form
/// feed in the indentation of a line of the chain, a line that does not start with the `if`'s
/// indentation (a comment-only line apart), or tab-indented lines under a unit whose width is not
/// a multiple of a tab stop.
///
/// When `arms` hold only the first arms of the chain (fewer than it has conditions), the `case`
/// arms are followed by `case _:` at the same level, and under it the source of the rest of the
/// chain from the `elif` of the first arm left out to the end of the statement, with that `elif`
/// turned into `if` and every line indented two units more than the original `if`. Comments in the
/// rest stay where they are; the same conditions as above, and no multi-line string in a condition
/// of the rest, make the rewrite not exact.
pub(crate) fn match_text(
    stmt: &StmtIf,
    subject: &str,
    arms: &[Arm],
    source: &str,
    comment_ranges: &CommentRanges,
) -> Option<String> {
    if arms.iter().any(|arm| comment_ranges.intersects(arm.header)) {
        return None;
    }
    if bodies(stmt).any(|body| has_multi_line_string(body, source)) {
        return None;
    }
    // With a prefix of the chain, the rest of it is kept as written, from its first `elif`.
    let remainder = if arms.len() < conditions(stmt).len() {
        let clauses = &stmt.elif_else_clauses[arms.len().checked_sub(1)?..];
        if clauses
            .iter()
            .filter_map(|clause| clause.test.as_ref())
            .any(|test| has_multi_line_string_in_expr(test, source))
        {
            return None;
        }
        Some(clauses.first()?.range.start())
    } else {
        None
    };
    if arms
        .iter()
        .flat_map(|arm| &arm.patterns)
        .any(|pattern| has_line_break(&source[pattern.range]))
    {
        return None;
    }

    if lines_with_endings(&source[stmt.range()])
        .into_iter()
        .skip(1)
        .any(|line| leading_whitespace(line).contains('\x0c'))
    {
        return None;
    }

    let if_indent = line_indent(source, stmt.start())?;
    let unit = indent_unit(arms, source, if_indent)?;
    let newline = find_newline(source).map_or("\n", |(_, ending)| ending.as_str());

    let mut text = format!("match {subject}:{newline}{if_indent}{unit}");
    for (index, arm) in arms.iter().enumerate() {
        let end = arms
            .get(index + 1)
            .map_or(remainder.unwrap_or(stmt.end()), |next| next.header.start());
        let segment = &source[TextRange::new(arm.header.end(), end)];
        text.push_str("case ");
        if arm.patterns.is_empty() {
            text.push('_');
        } else {
            let patterns: Vec<&str> = arm
                .patterns
                .iter()
                .map(|pattern| {
                    pattern
                        .canonical
                        .as_deref()
                        .unwrap_or(&source[pattern.range])
                })
                .collect();
            text.push_str(&patterns.join(" | "));
        }
        text.push(':');
        reindent(segment, if_indent, unit, &mut text)?;
    }
    if let Some(remainder) = remainder {
        // `case _:` holds the rest of the chain, one level deeper than the other cases: its `elif`
        // becomes the `if`, and its lines get two units.
        let double_unit = format!("{unit}{unit}");
        let rest = &source[TextRange::new(remainder, stmt.end())];
        let rest = format!("if{}", rest.strip_prefix("elif")?);
        text.push_str("case _:");
        text.push_str(newline);
        text.push_str(if_indent);
        text.push_str(&double_unit);
        reindent(&rest, if_indent, &double_unit, &mut text)?;
    }
    Some(text)
}

/// The statements of each arm of `stmt`.
pub(crate) fn bodies(stmt: &StmtIf) -> impl Iterator<Item = &[Stmt]> {
    std::iter::once(&stmt.body[..])
        .chain(stmt.elif_else_clauses.iter().map(|clause| &clause.body[..]))
}

/// Whether a string, bytes, f-string or t-string literal part in `body` spans lines.
pub(super) fn has_multi_line_string(body: &[Stmt], source: &str) -> bool {
    let mut scan = MultiLineStrings {
        source,
        found: false,
    };
    scan.visit_body(body);
    scan.found
}

/// Whether a string, bytes, f-string or t-string literal part in `expr` spans lines.
pub(super) fn has_multi_line_string_in_expr(expr: &Expr, source: &str) -> bool {
    let mut scan = MultiLineStrings {
        source,
        found: false,
    };
    scan.visit_expr(expr);
    scan.found
}

/// Whether a backslash directly before a line ending sits in `range`, outside a comment.
pub(super) fn has_line_continuation(
    range: TextRange,
    source: &str,
    comment_ranges: &CommentRanges,
) -> bool {
    let text = &source[range];
    text.match_indices('\\').any(|(index, _)| {
        let after = &text.as_bytes()[index + 1..];
        let at_line_end = after.starts_with(b"\n") || after.starts_with(b"\r");
        let offset = range.start() + TextSize::of(&text[..index]);
        at_line_end && !comment_ranges.intersects(TextRange::at(offset, TextSize::of('\\')))
    })
}

/// Whether the first statement of `arm`'s body is on the line of its header colon.
pub(super) fn body_on_header_line(arm: &Arm, source: &str) -> bool {
    !has_line_break(&source[TextRange::new(arm.header.end(), arm.body.start())])
}

fn has_line_break(text: &str) -> bool {
    text.contains(['\n', '\r'])
}

/// The indentation of the line `offset` is on, when only blanks come before `offset` on it.
pub(super) fn line_indent(source: &str, offset: TextSize) -> Option<&str> {
    let before = &source[..usize::from(offset)];
    let line_start = before.rfind(['\n', '\r']).map_or(0, |index| index + 1);
    let indent = &before[line_start..];
    indent
        .chars()
        .all(|c| c == ' ' || c == '\t')
        .then_some(indent)
}

/// The indent unit: how much deeper the first body that starts on its own line is than the `if`.
/// A chain with all bodies on their header lines shows none: tabs if the `if` is tab-indented,
/// four spaces otherwise.
pub(super) fn indent_unit<'s>(arms: &[Arm], source: &'s str, if_indent: &str) -> Option<&'s str> {
    let Some(arm) = arms.iter().find(|arm| !body_on_header_line(arm, source)) else {
        return Some(if if_indent.contains('\t') {
            "\t"
        } else {
            DEFAULT_UNIT
        });
    };
    let body_indent = line_indent(source, arm.body.start())?;
    let unit = body_indent.strip_prefix(if_indent)?;
    (!unit.is_empty()).then_some(unit)
}

/// The blanks (space, tab, form feed) a line starts with.
fn leading_whitespace(line: &str) -> &str {
    let end = line
        .find(|c| !matches!(c, ' ' | '\t' | '\x0c'))
        .unwrap_or(line.len());
    &line[..end]
}

/// The column the text `indent` of spaces and tabs ends at; a tab moves to the next tab stop.
fn column(indent: &str) -> usize {
    indent.chars().fold(0, |column, c| {
        if c == '\t' {
            (column / TAB_STOP + 1) * TAB_STOP
        } else {
            column + 1
        }
    })
}

/// Appends `segment` with one `unit` inserted after `if_indent` on every line but its first. A line
/// that is blank and ends with a line ending is left alone, and a comment-only line that does not
/// start with `if_indent` gets the unit in front. The last line, which has no line ending, is the
/// indentation of the next keyword and gets the unit too. `None` when a line does not start with
/// `if_indent`, or when a tab after `if_indent` would no longer reach the same depth below the
/// `match` because the unit is not a whole number of tab stops wide.
fn reindent(segment: &str, if_indent: &str, unit: &str, out: &mut String) -> Option<()> {
    let shift = column(&format!("{if_indent}{unit}")) - column(if_indent);
    let mut lines = lines_with_endings(segment).into_iter();
    if let Some(first) = lines.next() {
        out.push_str(first);
    }
    for line in lines {
        let content = line.trim_end_matches(['\r', '\n']);
        let terminated = content.len() != line.len();
        if terminated && content.trim().is_empty() {
            out.push_str(line);
        } else if let Some(rest) = line.strip_prefix(if_indent) {
            if leading_whitespace(rest).contains('\t') && !shift.is_multiple_of(TAB_STOP) {
                return None;
            }
            out.push_str(if_indent);
            out.push_str(unit);
            out.push_str(rest);
        } else if content.trim_start().starts_with('#') {
            out.push_str(unit);
            out.push_str(line);
        } else {
            return None;
        }
    }
    Some(())
}

/// The lines of `text`, each with its line ending (`\n`, `\r\n` or `\r`); the last one is the text
/// after the final line ending, possibly empty.
fn lines_with_endings(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\n' => index += 1,
            b'\r' => {
                index += if bytes.get(index + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                }
            }
            _ => {
                index += 1;
                continue;
            }
        }
        lines.push(&text[start..index]);
        start = index;
    }
    lines.push(&text[start..]);
    lines
}

/// Finds a literal part whose source holds a line break.
struct MultiLineStrings<'s> {
    source: &'s str,
    found: bool,
}

impl MultiLineStrings<'_> {
    fn check(&mut self, range: TextRange) {
        self.found |= has_line_break(&self.source[range]);
    }
}

impl<'a> SourceOrderVisitor<'a> for MultiLineStrings<'_> {
    fn enter_node(&mut self, _node: AnyNodeRef<'a>) -> TraversalSignal {
        if self.found {
            TraversalSignal::Skip
        } else {
            TraversalSignal::Traverse
        }
    }

    fn visit_string_literal(&mut self, string_literal: &'a StringLiteral) {
        self.check(string_literal.range);
    }

    fn visit_bytes_literal(&mut self, bytes_literal: &'a BytesLiteral) {
        self.check(bytes_literal.range);
    }

    fn visit_f_string(&mut self, f_string: &'a FString) {
        self.check(f_string.range);
        walk_f_string(self, f_string);
    }

    fn visit_t_string(&mut self, t_string: &'a TString) {
        self.check(t_string.range);
        walk_t_string(self, t_string);
    }
}
