//! KNR002 `isinstance-chain-to-match`: an `if`/`elif` chain of `isinstance` checks on one subject.
//!
//! [`check_if`] is the checker hook: it parses the chain, reports it on its first header and
//! attaches the rewrite into a `match` with class patterns (`case int() | str():`). The arms,
//! the text bail-outs and the `match` text are built by the module [`match_chain`], which this
//! rule shares with KNR001; what decides whether the rewrite is equivalent stays here. The
//! semantics are in `docs/rules/KNR002.md`.
//!
//! A chain whose first arms are `isinstance` checks and a later one is not is converted in part:
//! the prefix becomes `case` arms and the rest stays an `if`/`elif`/`else` under `case _:`. Only
//! the classes of the prefix count for the verdict, and the prefix plus the `case _:` must reach
//! `min-branches`.
//!
//! Why the rewrite is equivalent. `case C():` with no arguments is `isinstance(subject, C)`,
//! evaluated on the first arm that reaches it and by the interpreter's own `isinstance`, so the
//! chain and the `match` pick the same arm when four things hold:
//!
//! - the name `isinstance` in the chain is the builtin: `match` never looks it up, so a module
//!   that binds the name anywhere gets a `DisplayOnly` fix;
//! - the class expression is a class: `isinstance(x, NUMBERS)` accepts a tuple and
//!   `isinstance(x, IntOrStr)` a union, `case NUMBERS():` raises a `TypeError` for both. Only an
//!   unshadowed builtin type or a [safe class](bindings::ModuleBindings::is_safe_class) is
//!   proven to be a class from syntax; any other name, and every dotted name, is `Unsafe`, and
//!   so is every name when a star import may have rebound it;
//! - the class is looked up as late as before: the chain looks a class up when its arm is
//!   tested, and so does a `case`, but a tuple looks every item up before the check while
//!   `case A() | B():` looks `B` up only when `A()` failed. A safe class after the first item of
//!   a tuple is `Unsafe` (a builtin is always bound, so it cannot differ);
//! - the subject is read as often as before: `match` evaluates it once and the chain once per
//!   arm, so only a plain name, or one attribute of a module that every binding of the module
//!   imports (see [`subject_applicability`]), is proven; any other attribute chain may be a
//!   property and is `Unsafe`.
//!
//! Text problems rank apart from equivalence: a rewrite that is not exact (a comment in a header,
//! a multi-line string in a body) is reported without a fix, and one that is exact but moves
//! a line continuation or a body on a header line is `DisplayOnly`. The weakest verdict wins.

use knar_diagnostics::{Applicability, Diagnostic, Fix};
use knar_python::ast::{Expr, StmtIf};
use knar_python::text_size::Ranged;
use knar_python::trivia::CommentRanges;

use crate::checker::Checker;
use crate::registry::Rule;
use crate::rules::match_chain::{
    self, CasePattern, PatternKind, TextBailOut, conditions, dotted_text, flatten_or, match_fix,
    subject_applicability,
};

mod bindings;

pub(crate) use bindings::ModuleBindings;

/// The builtin types a chain may name and still get a `Safe` fix, as long as the module does not
/// bind the name.
const BUILTIN_TYPES: [&str; 14] = [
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

/// The name `isinstance` that a chain calls.
const ISINSTANCE: &str = "isinstance";

/// One class named by a chain, as the evidence for the verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ClassRef {
    /// The canonical dotted text of the class.
    name: String,
    /// Its index in the tuple it was written in; 0 when it was not in a tuple.
    position: usize,
}

/// A chain accepted by [`parse_chain`].
struct ParsedChain {
    /// Canonical dotted text of the subject.
    subject: String,
    /// One list of class patterns per `if`/`elif` condition, in source order.
    patterns: Vec<Vec<CasePattern>>,
    /// Every class the chain names, in source order.
    classes: Vec<ClassRef>,
}

/// Reports `stmt` when it is an `isinstance` chain. A chain is reported once, on its outermost
/// `if`: `elif` clauses are not statements.
pub(crate) fn check_if(checker: &mut Checker, stmt: &StmtIf) {
    let Some(bindings) = checker.module_bindings() else {
        return;
    };
    let min_branches = checker
        .rule_options()
        .isinstance_chain_to_match
        .min_branches;
    let Some(diagnostic) = analyze(
        stmt,
        checker.source(),
        checker.comment_ranges(),
        bindings,
        min_branches,
    ) else {
        return;
    };
    checker.report(diagnostic);
}

/// The diagnostic for the chain headed by `stmt`, or `None` when it is not a reported chain.
fn analyze(
    stmt: &StmtIf,
    source: &str,
    comment_ranges: &CommentRanges,
    bindings: &ModuleBindings,
    min_branches: usize,
) -> Option<Diagnostic> {
    if stmt.elif_else_clauses.len() + 1 < min_branches {
        return None;
    }
    let chain = parse_chain(stmt)?;
    let prefix_len = chain.patterns.len();
    if prefix_len < conditions(stmt).len() && prefix_len + 1 < min_branches {
        return None;
    }
    let (arms, bail_out) = match_chain::arms(stmt, chain.patterns, source, comment_ranges)?;
    let first_arm = arms.first()?;

    let applicability = applicability(&chain.classes, bindings, bail_out)
        .max(subject_applicability(&chain.subject, bindings));
    let fix: Option<Fix> = match_fix(
        stmt,
        &chain.subject,
        &arms,
        applicability,
        source,
        comment_ranges,
    );
    let message = format!(
        "Convert `isinstance` chain on `{}` to `match`",
        chain.subject
    );
    let diagnostic = Diagnostic::rule(
        Rule::IsinstanceChainToMatch.code(),
        message,
        first_arm.header,
    );
    Some(match fix {
        Some(fix) => diagnostic.with_fix(fix),
        None => diagnostic,
    })
}

/// Parses the conditions of the chain from the first: the longest prefix of conditions that are
/// each an `isinstance` check, or an `or` of them, on one subject, against a name, a dotted name
/// or a non-empty tuple of them. The prefix ends at the first condition that is not one (the
/// subject of the chain is the one of its first condition); `None` when the first is not.
fn parse_chain(stmt: &StmtIf) -> Option<ParsedChain> {
    let mut subject: Option<String> = None;
    let mut patterns = Vec::new();
    let mut classes = Vec::new();
    for condition in conditions(stmt) {
        let Some(parsed) = parse_condition(condition, subject.as_deref()) else {
            break;
        };
        subject.get_or_insert(parsed.subject);
        patterns.push(parsed.patterns);
        classes.extend(parsed.classes);
    }
    Some(ParsedChain {
        subject: subject?,
        patterns,
        classes,
    })
}

/// One condition accepted by [`parse_condition`].
struct ParsedCondition {
    /// Canonical dotted text of the subject.
    subject: String,
    /// The class patterns of the condition, in source order.
    patterns: Vec<CasePattern>,
    /// The classes the condition names, in source order.
    classes: Vec<ClassRef>,
}

/// Parses one `if`/`elif` condition: `None` unless it is an `isinstance` check, or an `or` of
/// them, on one subject (`expected` when the chain has one already).
fn parse_condition(condition: &Expr, expected: Option<&str>) -> Option<ParsedCondition> {
    let mut operands = Vec::new();
    flatten_or(condition, &mut operands);
    let mut subject = expected.map(str::to_string);
    let mut patterns = Vec::new();
    let mut classes = Vec::new();
    for operand in operands {
        let (checked, class_info) = isinstance_call(operand)?;
        let text = dotted_text(checked)?;
        if subject.get_or_insert_with(|| text.clone()) != &text {
            return None;
        }
        let items: Vec<&Expr> = match class_info {
            Expr::Tuple(tuple) if tuple.elts.is_empty() => return None,
            Expr::Tuple(tuple) => tuple.elts.iter().collect(),
            single => vec![single],
        };
        for (position, item) in items.into_iter().enumerate() {
            let name = dotted_text(item)?;
            patterns.push(CasePattern {
                range: item.range(),
                canonical: Some(format!("{name}()")),
                kind: PatternKind::Class,
            });
            classes.push(ClassRef { name, position });
        }
    }
    Some(ParsedCondition {
        subject: subject?,
        patterns,
        classes,
    })
}

/// The two arguments of a call of the bare name `isinstance` with exactly two positional
/// arguments and no keywords. A starred argument is still returned: it is neither a name nor a
/// tuple, so the caller turns it down.
fn isinstance_call(expr: &Expr) -> Option<(&Expr, &Expr)> {
    let Expr::Call(call) = expr else {
        return None;
    };
    let Expr::Name(func) = &*call.func else {
        return None;
    };
    if func.id.as_str() != ISINSTANCE || !call.arguments.keywords.is_empty() {
        return None;
    }
    match &*call.arguments.args {
        [checked, class_info] => Some((checked, class_info)),
        _ => None,
    }
}

/// How far the rewrite can be trusted: `DisplayOnly` when the name `isinstance` is bound in the
/// module or the text moves a line continuation or a body on a header line, `Unsafe` when a class
/// is not proven to be one (or a star import may have rebound a name), `Safe` otherwise. The
/// subject of the chain is weighed apart, by [`subject_applicability`].
fn applicability(
    classes: &[ClassRef],
    bindings: &ModuleBindings,
    bail_out: Option<TextBailOut>,
) -> Applicability {
    let text_is_not_proven = matches!(
        bail_out,
        Some(TextBailOut::LineContinuation | TextBailOut::BodyOnHeaderLine)
    );
    if bindings.is_bound(ISINSTANCE) || text_is_not_proven {
        Applicability::DisplayOnly
    } else if bindings.has_star_import()
        || !classes.iter().all(|class| is_proven_class(class, bindings))
    {
        Applicability::Unsafe
    } else {
        Applicability::Safe
    }
}

/// Whether `class` is proven to be a class that `case C():` looks up at the same time as the
/// chain does: an unbound builtin type, or a safe class at the first position of its tuple.
fn is_proven_class(class: &ClassRef, bindings: &ModuleBindings) -> bool {
    if class.name.contains('.') {
        return false;
    }
    if BUILTIN_TYPES.contains(&class.name.as_str()) && !bindings.is_bound(&class.name) {
        return true;
    }
    class.position == 0 && bindings.is_safe_class(&class.name)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod subject_tests;
