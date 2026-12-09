//! Whether a chain KNR001 reports can be a dict dispatch, for a target below Python 3.10.
//!
//! The dispatch runs every arm as a `lambda` and looks the subject up in a dict, so it is only
//! offered when that cannot be told from the chain by anything but the cases the rule's fix is
//! `Unsafe` for (an unhashable subject, an `__eq__` that disagrees with the key). [`plan`] returns
//! the text of the dispatch, or `None` when the chain does not fit:
//!
//! - every arm is one expression statement, or every arm is one `return <expr>` and the chain has
//!   an `else`, so that no arm falls through;
//! - a chain Ruff's SIM116 already reports is left to it (see [`is_sim116_chain`]);
//! - no arm compares with `is`, and no two keys are equal as dict keys (`1`, `1.0`), or are a
//!   complex or an infinite number;
//! - no body holds what means something else inside a `lambda`: `yield`, `await`, `:=`, an
//!   async comprehension, a call of `super()`, `locals()`, `vars()` or `dir()` without arguments,
//!   a call of `eval` or `exec`;
//! - the chain is not in a class body, where a `lambda` cannot see the names of the class.
//!
//! The chain must also be one KNR001 reports with a fix on 3.10: every reason it has no `match`
//! fix (a repeated value, `== None`, a set, a comment in a header, ...) is a reason for no report.

use std::collections::HashSet;

use knar_python::ast::helpers::contains_effect;
use knar_python::ast::visitor::{self, Visitor};
use knar_python::ast::{CmpOp, Comprehension, Expr, Stmt, StmtIf};
use knar_python::text_size::Ranged;

use super::{IfChain, ValueKey, Verdict};
use crate::rules::match_chain::{Dispatch, DispatchArm, PatternKind, bodies, conditions};

/// Numbers of at least this size (2^100) are not compared exactly.
const EXACT_LIMIT: f64 = (1_u128 << 100) as f64;

/// A number as a dict key sees it: `1`, `1.0` and `1e0` are one key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum NumberKey {
    /// An int, or a float with no fraction, below [`EXACT_LIMIT`].
    Exact(i128),
    /// The bits of a float with a fraction.
    Fraction(u64),
    /// A number too large to compare exactly: any two are taken as equal.
    Large,
}

/// The dispatch for `chain`, headed by `stmt`, or `None` when the chain is not reported on a
/// target below 3.10. `in_class_body` says whether the nearest scope of `stmt` is a class body.
pub(super) fn plan(
    stmt: &StmtIf,
    chain: &IfChain,
    source: &str,
    in_class_body: bool,
) -> Option<Dispatch> {
    if in_class_body || chain.verdict != Verdict::Fixable {
        return None;
    }
    let compares_with_is = chain
        .arms
        .iter()
        .flat_map(|arm| &arm.patterns)
        .any(|pattern| pattern.kind == PatternKind::Singleton);
    if compares_with_is || !are_distinct_dict_keys(&chain.keys) {
        return None;
    }

    let (returns, values) = arm_values(stmt)?;
    let has_else = stmt
        .elif_else_clauses
        .last()
        .is_some_and(|clause| clause.test.is_none());
    if returns && !has_else {
        return None;
    }
    let tested = if has_else {
        values.len() - 1
    } else {
        values.len()
    };
    if returns && is_sim116_chain(stmt, &values) {
        return None;
    }
    if values
        .iter()
        .any(|value| behaves_differently_in_lambda(value))
    {
        return None;
    }

    let arms = chain
        .arms
        .iter()
        .zip(&values)
        .take(tested)
        .map(|(arm, value)| DispatchArm {
            keys: arm
                .patterns
                .iter()
                .map(|pattern| {
                    pattern
                        .canonical
                        .clone()
                        .unwrap_or_else(|| source[pattern.range].to_string())
                })
                .collect(),
            body: lambda_body(value, source),
        })
        .collect();
    let default = match values.get(tested) {
        Some(value) => lambda_body(value, source),
        None => "None".to_string(),
    };
    Some(Dispatch {
        subject: chain.subject.clone(),
        returns,
        arms,
        default,
    })
}

/// Whether the chain returns, and the expression of every arm in source order (the `else`
/// included). `None` unless each arm is one expression statement, or each is one `return` with a
/// value.
fn arm_values(stmt: &StmtIf) -> Option<(bool, Vec<&Expr>)> {
    let mut returns = None;
    let mut values = Vec::new();
    for body in bodies(stmt) {
        let [only] = body else { return None };
        let (is_return, value) = match only {
            Stmt::Expr(expression) => (false, &*expression.value),
            Stmt::Return(statement) => (true, statement.value.as_deref()?),
            _ => return None,
        };
        if *returns.get_or_insert(is_return) != is_return {
            return None;
        }
        values.push(value);
    }
    Some((returns?, values))
}

/// The text after `lambda:`: the source of `value`, in parentheses when it is a bare tuple.
fn lambda_body(value: &Expr, source: &str) -> String {
    let text = &source[value.range()];
    match value {
        Expr::Tuple(tuple) if !tuple.parenthesized => format!("({text})"),
        _ => text.to_string(),
    }
}

/// Whether Ruff's SIM116 reports the chain, which knar leaves to it: every condition is
/// `<name> == <literal>` on one plain name, at least three of them (no `in`, no `or`, no attribute subject, no dotted key,
/// no comparison written the other way round, no negative number), and every returned value, the
/// `else` included, is free of effects in Ruff's sense (`contains_effect`: a name, an attribute, a
/// literal, a container of them; not a call, a subscript or arithmetic on a name).
fn is_sim116_chain(stmt: &StmtIf, values: &[&Expr]) -> bool {
    let tests = conditions(stmt);
    // SIM116 needs three comparisons: a chain of two and an `else` is not its case.
    if tests.len() < 3 {
        return false;
    }
    let mut subject = None;
    for test in tests {
        let Expr::Compare(compare) = test else {
            return false;
        };
        let ([CmpOp::Eq], [Expr::Name(name), key]) = (&*compare.ops, &*compare.operands) else {
            return false;
        };
        if !is_literal(key) || *subject.get_or_insert(&name.id) != &name.id {
            return false;
        }
    }
    // Without a semantic model every name might be a builtin: that only leaves more chains to
    // Ruff.
    values.iter().all(|value| !contains_effect(value, |_| true))
}

/// A number, string, bytes, `True`, `False` or `None` literal.
fn is_literal(value: &Expr) -> bool {
    matches!(
        value,
        Expr::NumberLiteral(_)
            | Expr::StringLiteral(_)
            | Expr::BytesLiteral(_)
            | Expr::BooleanLiteral(_)
            | Expr::NoneLiteral(_)
    )
}

/// Whether the keys can be the keys of one dict that keeps every arm: no two are equal, and none
/// is a complex number, an infinite float or `None`/`True`/`False`.
fn are_distinct_dict_keys(keys: &[ValueKey]) -> bool {
    let mut numbers = HashSet::new();
    for key in keys {
        let number = match key {
            ValueKey::Int { negative, digits } => int_key(*negative, digits),
            ValueKey::Float(text) => match float_key(text) {
                Some(number) => number,
                None => return false,
            },
            ValueKey::Complex(_) | ValueKey::Singleton(_) => return false,
            ValueKey::Str(_) | ValueKey::Bytes(_) | ValueKey::Dotted(_) => {
                continue;
            }
        };
        if !numbers.insert(number) {
            return false;
        }
    }
    true
}

fn int_key(negative: bool, digits: &str) -> NumberKey {
    let signed = if negative {
        format!("-{digits}")
    } else {
        digits.to_string()
    };
    match signed.parse::<i128>() {
        Ok(value) if value.unsigned_abs() < 1_u128 << 100 => NumberKey::Exact(value),
        _ => NumberKey::Large,
    }
}

/// The key of a float literal (its text, sign included); `None` when it is infinite or cannot be
/// read.
fn float_key(text: &str) -> Option<NumberKey> {
    let value: f64 = text.replace('_', "").parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    Some(if value.fract() != 0.0 {
        NumberKey::Fraction(value.to_bits())
    } else if value.abs() < EXACT_LIMIT {
        // A float with no fraction below 2^100 is an exact integer.
        NumberKey::Exact(value as i128)
    } else {
        NumberKey::Large
    })
}

/// Whether `value` holds something that means something else inside a `lambda` than in the
/// function that holds the chain.
fn behaves_differently_in_lambda(value: &Expr) -> bool {
    let mut scan = LambdaHazards { found: false };
    scan.visit_expr(value);
    scan.found
}

/// Finds a `yield`, `await`, `:=`, async comprehension, or a call whose result depends on the
/// scope it runs in. It descends into nested lambdas and comprehensions: a hazard there is a
/// hazard of the body too, for the names it sees.
struct LambdaHazards {
    found: bool,
}

impl<'a> Visitor<'a> for LambdaHazards {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if self.found {
            return;
        }
        match expr {
            Expr::Yield(_) | Expr::YieldFrom(_) | Expr::Await(_) | Expr::Named(_) => {
                self.found = true;
                return;
            }
            Expr::Call(call) => {
                if let Expr::Name(name) = &*call.func {
                    let no_arguments =
                        call.arguments.args.is_empty() && call.arguments.keywords.is_empty();
                    self.found |= match name.id.as_str() {
                        "eval" | "exec" => true,
                        "super" | "locals" | "vars" | "dir" => no_arguments,
                        _ => false,
                    };
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }

    fn visit_comprehension(&mut self, comprehension: &'a Comprehension) {
        self.found |= comprehension.is_async;
        visitor::walk_comprehension(self, comprehension);
    }
}
