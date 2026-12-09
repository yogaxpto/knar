//! The text of the dict dispatch that replaces a reported chain on a target below Python 3.10,
//! where there is no `match` statement.
//!
//! The rule decides whether the chain can be a dispatch and hands over the key and body text of
//! every arm ([`Dispatch`]); this module only lays it out:
//!
//! ```text
//! {
//!     <last key>: lambda: <its body>,
//!     ...
//!     <first key>: lambda: <its body>,
//! }.get(<subject>, lambda: <default>)()
//! ```
//!
//! The keys are written last first so that, when two of them are equal at run time (an enum alias),
//! the first arm of the chain is the one that stays in the dict. The dispatch has no place for a
//! comment, so a chain with one in its range gets no fix.

use knar_diagnostics::{Applicability, Edit, Fix};
use knar_python::ast::StmtIf;
use knar_python::source_file::find_newline;
use knar_python::text_size::Ranged;
use knar_python::trivia::CommentRanges;

use super::Arm;
use super::fix::{indent_unit, line_indent};

/// What the dispatch is built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dispatch {
    /// Canonical text of the subject: `status`, `self.kind`.
    pub subject: String,
    /// Whether the chain returns its value: the dispatch is then `return {...}.get(...)()`.
    pub returns: bool,
    /// The `if` and `elif` arms in source order.
    pub arms: Vec<DispatchArm>,
    /// The text of the `else` expression, or `None` for a chain without an `else`.
    pub default: String,
}

/// One `if` or `elif` arm: every value its condition compares the subject with, and the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DispatchArm {
    /// Source text of each compared value, in source order.
    pub keys: Vec<String>,
    /// Source text of the expression the arm runs or returns, parenthesised when it is a bare
    /// tuple, so that it can follow `lambda:`.
    pub body: String,
}

/// The fix that replaces `stmt` with the dispatch: one `Unsafe` edit over the whole statement.
/// `chain_arms` are the arms of the chain, whose bodies give the indent unit. `None` when the
/// statement holds a comment, or the indentation of the chain cannot be read.
pub(crate) fn dispatch_fix(
    stmt: &StmtIf,
    chain_arms: &[Arm],
    dispatch: &Dispatch,
    source: &str,
    comment_ranges: &CommentRanges,
) -> Option<Fix> {
    if !comment_ranges.comments_in_range(stmt.range()).is_empty() {
        return None;
    }
    let text = dispatch_text(stmt, chain_arms, dispatch, source)?;
    let edit = Edit::replacement(text, stmt.range());
    let fix = Fix::new(vec![edit], Applicability::Unsafe).ok()?;
    Some(fix.with_message("Convert to a dict dispatch"))
}

/// The source of the dispatch, at the indentation of `stmt`, one key per line.
fn dispatch_text(
    stmt: &StmtIf,
    chain_arms: &[Arm],
    dispatch: &Dispatch,
    source: &str,
) -> Option<String> {
    let if_indent = line_indent(source, stmt.start())?;
    let unit = indent_unit(chain_arms, source, if_indent)?;
    let newline = find_newline(source).map_or("\n", |(_, ending)| ending.as_str());

    let mut text = String::new();
    if dispatch.returns {
        text.push_str("return ");
    }
    text.push('{');
    text.push_str(newline);
    for arm in dispatch.arms.iter().rev() {
        for key in arm.keys.iter().rev() {
            text.push_str(&format!(
                "{if_indent}{unit}{key}: lambda: {},{newline}",
                arm.body
            ));
        }
    }
    text.push_str(&format!(
        "{if_indent}}}.get({}, lambda: {})()",
        dispatch.subject, dispatch.default
    ));
    Some(text)
}
