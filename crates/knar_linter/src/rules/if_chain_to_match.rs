//! KNR001 `if-chain-to-match`: an `if`/`elif` chain that compares one subject against literals.
//!
//! [`analyze`] parses a chain into an [`IfChain`], the shape the fix rewrites into a `match`
//! statement, and decides whether that rewrite is equivalent ([`Verdict::Fixable`], under the
//! assumptions of "What Safe means" in `knar-build-guide.md` §6) or
//! only worth reporting ([`Verdict::NoFix`]). [`check_if`] is the checker hook that reports it and
//! attaches the rewrite: a `Safe` fix for a fixable chain on a plain name or on one attribute of an
//! imported module, an `Unsafe` one for a fixable chain on any other attribute chain, a
//! `DisplayOnly` one for a chain whose rewrite is exact but not proven equivalent, and none when
//! the text cannot be rewritten exactly. The arms, the text bail-outs and the `match` text are built by the module
//! [`match_chain`], which this rule shares with the other rules that rewrite a chain; what
//! decides whether the rewrite is equivalent stays here.
//!
//! A chain whose first arms fit and whose next arm does not (a different subject, a bare name, a
//! call, ...) or has a reason of its own to be display-only (`== True`, a set, a float compared
//! first, ...) is partial: [`analyze_for_match`] gives the arms that fit, as long as the chain
//! has `min-branches` arms counting the `case _:` that holds the rest, and the fix keeps the rest
//! verbatim under `case _:`. The verdict is the prefix's. [`analyze`] is the whole chain only.
//!
//! On a target below Python 3.10 there is no `match`: the rule then reports only the whole chains
//! [`dict_dispatch`] accepts, with an `Unsafe` dict dispatch fix, and nothing else.
//!
//! The semantics are in `docs/rules/KNR001.md`. The decisions that keep the rewrite correct:
//! a value that is a bare name is never a pattern (`case LIMIT:` would capture), the subject is a
//! plain name or attribute chain, `match` reads it once where the chain reads it per branch, which
//! is proven the same only for a name and for `M.a` on an imported module (any other attribute
//! may be a property, so its fix is `Unsafe`; see [`subject_applicability`]), and
//! `== None/True/False` is reported without a fix (`match` compares those with `is`).
//!
//! Two more shapes are reported with a `DisplayOnly` rewrite because `case` does not evaluate
//! them the way the chain does. `x in {...}` hashes the subject, so an unhashable subject (or one
//! whose hash disagrees with its `==`) behaves differently from `case 1 | 2:`, which compares
//! with `==`. A comparison Python evaluates as `value == subject` (a flipped `==`, or an item of
//! an `in` tuple or list) runs the left operand's `__eq__` first, and `float` and `complex`
//! answer an `int` subclass themselves, while `case` runs `subject == value` and so reaches the
//! subclass's `__eq__`. A flipped `int`, `str` or `bytes` literal is safe: their `__eq__` returns
//! `NotImplemented` for another type, and a subclass's reflected `__eq__` runs first either way.

use std::collections::HashSet;

use knar_diagnostics::{Applicability, Diagnostic, Fix};
use knar_python::ast::{CmpOp, Expr, Number, PythonVersion, StmtIf, UnaryOp};
use knar_python::text_size::{Ranged, TextRange, TextSize};
use knar_python::trivia::CommentRanges;

use crate::checker::Checker;
use crate::registry::Rule;
use crate::rules::isinstance_chain::ModuleBindings;
use crate::rules::match_chain::{
    self, Arm, CasePattern, PatternKind, TextBailOut, conditions, dispatch_fix, dotted_text,
    flatten_or, match_fix, subject_applicability,
};

mod dict_dispatch;

/// The parsed chain. The fix builder builds the `match` from this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IfChain {
    /// Dotted text of the subject: `status`, `self.kind` (canonical, no spaces).
    pub subject: String,
    /// The arms in source order; a final `else` arm has no patterns (it becomes `case _:`).
    pub arms: Vec<Arm>,
    /// What each pattern compares with, in the order of the patterns of `arms`.
    keys: Vec<ValueKey>,
    /// Whether the chain can be rewritten without changing behaviour.
    pub verdict: Verdict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    Fixable,
    NoFix(NoFixReason),
}

/// Why a reported chain gets no fix. When several apply, the first in this order wins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoFixReason {
    /// Source text of the repeated value (its second occurrence).
    DuplicatePattern(String),
    /// `x == None/True/False` (or flipped): `match` would compare with `is`.
    EqualsSingleton,
    /// None/True/False inside an `in` collection.
    SingletonInMembership,
    /// A comment between an if/elif/else keyword and its colon would be lost.
    CommentInHeader,
    /// A string, bytes, f-string or t-string literal in a body spans lines: indenting the body
    /// would change its value.
    MultiLineString,
    /// A backslash line continuation in a body.
    LineContinuation,
    /// An arm's first body statement is on the line of its header colon.
    BodyOnHeaderLine,
    /// `x in {...}`: a set hashes the subject, `case` compares it with `==`, so an unhashable
    /// subject, or one whose hash disagrees with its `==`, behaves differently.
    SetMembership,
    /// Python evaluates the comparison as `value == subject` and the value's `__eq__` may answer
    /// for a subclass subject itself: a flipped `==` whose value is not an int, str or bytes
    /// literal (a float, a complex, a dotted name), or a float or complex item of an `in` tuple
    /// or list. `case` runs `subject == value`, which reaches the subclass's `__eq__` instead.
    LiteralComparedFirst,
}

/// What two patterns must share to be the same value. Cross-type equality (`1` / `1.0` / `True`)
/// is deliberately not detected.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ValueKey {
    Int { negative: bool, digits: String },
    Float(String),
    Complex(String),
    Str(String),
    Bytes(Vec<u8>),
    Dotted(String),
    Singleton(&'static str),
}

/// One supported comparison, normalised so the subject is not part of it.
struct Comparison<'a> {
    left: &'a Expr,
    op: CmpOp,
    right: &'a Expr,
}

/// What the patterns of one condition, or of a chain, contain, gathered while they are parsed.
#[derive(Default)]
struct Findings {
    patterns: Vec<(CasePattern, ValueKey)>,
    equals_singleton: bool,
    singleton_in_membership: bool,
    set_membership: bool,
    literal_compared_first: bool,
}

impl Findings {
    /// Whether the condition alone makes the chain display-only (every reason of [`NoFixReason`]
    /// that is a property of one arm). A chain stops being converted as a whole at such an arm.
    fn has_reason(&self) -> bool {
        self.equals_singleton
            || self.singleton_in_membership
            || self.set_membership
            || self.literal_compared_first
    }

    /// The findings of the conditions together.
    fn merge(parsed: Vec<Findings>) -> (Vec<usize>, Findings) {
        let mut all = Findings::default();
        let mut counts = Vec::new();
        for findings in parsed {
            counts.push(findings.patterns.len());
            all.patterns.extend(findings.patterns);
            all.equals_singleton |= findings.equals_singleton;
            all.singleton_in_membership |= findings.singleton_in_membership;
            all.set_membership |= findings.set_membership;
            all.literal_compared_first |= findings.literal_compared_first;
        }
        (counts, all)
    }
}

/// [`analyze_with`] with the default minimum of branches.
#[cfg(test)]
pub(crate) fn analyze(
    stmt: &StmtIf,
    source: &str,
    comment_ranges: &CommentRanges,
) -> Option<IfChain> {
    analyze_with(stmt, source, comment_ranges, crate::DEFAULT_MIN_BRANCHES)
}

/// Parses the chain headed by `stmt` for a `match` rewrite. `None` means the chain is not
/// reported.
///
/// The whole chain is the result when every arm fits and none has a reason of its own to be
/// display-only, and it needs at least `min_branches` arms. Otherwise the result is the prefix of
/// arms before the first arm that does not fit (a different subject, a bare name, a call, ...) or
/// that has such a reason ([`Findings::has_reason`]), when the prefix has an arm, and the prefix
/// plus the `case _:` that holds the rest of the chain makes `min_branches` arms: the chain is
/// partial, [`IfChain::arms`] holds the prefix only and the rest stays an `if` chain under
/// `case _:`. A chain with no such prefix is the whole chain with its reasons when every arm fits,
/// and is not reported otherwise.
fn analyze_for_match(
    stmt: &StmtIf,
    source: &str,
    comment_ranges: &CommentRanges,
    min_branches: usize,
) -> Option<IfChain> {
    let (subject, mut parsed) = parse_arms(stmt, source)?;
    let total = conditions(stmt).len();
    let fitting = fitting_len(&parsed);
    let prefix = parsed[..fitting]
        .iter()
        .flatten()
        .position(Findings::has_reason)
        .unwrap_or(fitting);
    let mut remainder = Vec::new();
    if (1..total).contains(&prefix) && prefix + 1 >= min_branches {
        remainder = parsed
            .split_off(prefix)
            .into_iter()
            .flatten()
            .flat_map(|findings| findings.patterns)
            .collect();
    } else if fitting < total || stmt.elif_else_clauses.len() + 1 < min_branches {
        return None;
    }
    let prefix_findings = parsed.into_iter().flatten().collect();
    build_chain(
        stmt,
        &subject,
        prefix_findings,
        remainder,
        source,
        comment_ranges,
    )
}

/// Parses the whole chain headed by `stmt`, which needs at least `min_branches` arms, every one
/// of them fitting the rule. `None` means the chain is not reported. The chain of a dict dispatch
/// is always this one: never partial.
pub(crate) fn analyze_with(
    stmt: &StmtIf,
    source: &str,
    comment_ranges: &CommentRanges,
    min_branches: usize,
) -> Option<IfChain> {
    if stmt.elif_else_clauses.len() + 1 < min_branches {
        return None;
    }
    let (subject, parsed) = parse_arms(stmt, source)?;
    let parsed = parsed.into_iter().collect::<Option<Vec<_>>>()?;
    build_chain(stmt, &subject, parsed, Vec::new(), source, comment_ranges)
}

/// Reports `stmt` when it is a chain [`analyze`] accepts. A chain is reported once, on its
/// outermost `if`: `elif` clauses are not statements.
pub(crate) fn check_if(checker: &mut Checker, stmt: &StmtIf) {
    if checker.target_version() < PythonVersion::PY310 {
        check_dispatch(checker, stmt);
        return;
    }
    let Some(bindings) = checker.module_bindings() else {
        return;
    };
    let min_branches = checker.rule_options().if_chain_to_match.min_branches;
    let Some(chain) = analyze_for_match(
        stmt,
        checker.source(),
        checker.comment_ranges(),
        min_branches,
    ) else {
        return;
    };
    let Some(first_arm) = chain.arms.first() else {
        return;
    };
    let fix = fix_of(
        stmt,
        &chain,
        bindings,
        checker.source(),
        checker.comment_ranges(),
    );
    let mut message = format!(
        "Convert `if`/`elif` chain on `{}` to `match`",
        chain.subject
    );
    if let Verdict::NoFix(NoFixReason::DuplicatePattern(value)) = &chain.verdict {
        message.push_str(&format!("; `{value}` is compared more than once"));
    }
    let diagnostic = Diagnostic::rule(Rule::IfChainToMatch.code(), message, first_arm.header);
    checker.report(match fix {
        Some(fix) => diagnostic.with_fix(fix),
        None => diagnostic,
    });
}

/// Reports `stmt` on a target below 3.10, where the fix is a dict dispatch: only when the chain
/// can be one (see [`dict_dispatch`]), and always with the `Unsafe` fix.
fn check_dispatch(checker: &mut Checker, stmt: &StmtIf) {
    let source = checker.source();
    let min_branches = checker.rule_options().if_chain_to_match.min_branches;
    let Some(chain) = analyze_with(stmt, source, checker.comment_ranges(), min_branches) else {
        return;
    };
    let Some(first_arm) = chain.arms.first() else {
        return;
    };
    let Some(dispatch) = dict_dispatch::plan(stmt, &chain, source, checker.in_class_body()) else {
        return;
    };
    let Some(fix) = dispatch_fix(
        stmt,
        &chain.arms,
        &dispatch,
        source,
        checker.comment_ranges(),
    ) else {
        return;
    };
    let message = format!(
        "Convert `if`/`elif` chain on `{}` to a dict dispatch",
        chain.subject
    );
    checker.report(
        Diagnostic::rule(Rule::IfChainToMatch.code(), message, first_arm.header).with_fix(fix),
    );
}

/// The rewrite of `stmt` into a `match`, when it is exact: `Safe` for a fixable chain,
/// `DisplayOnly` for one that is reported without a proven equivalence. A fixable chain whose
/// subject is not proven to be read the same way by a `match` (see [`subject_applicability`]) is
/// `Unsafe`.
fn fix_of(
    stmt: &StmtIf,
    chain: &IfChain,
    bindings: &ModuleBindings,
    source: &str,
    comment_ranges: &CommentRanges,
) -> Option<Fix> {
    let applicability = match chain.verdict {
        Verdict::Fixable => subject_applicability(&chain.subject, bindings),
        Verdict::NoFix(_) => Applicability::DisplayOnly,
    };
    match_fix(
        stmt,
        &chain.subject,
        &chain.arms,
        applicability,
        source,
        comment_ranges,
    )
}

/// The `or`-separated comparisons of one condition, each with exactly one operator.
fn comparisons_of(condition: &Expr) -> Option<Vec<Comparison<'_>>> {
    let mut operands = Vec::new();
    flatten_or(condition, &mut operands);
    operands
        .into_iter()
        .map(|operand| match operand {
            Expr::Compare(compare) => match (&*compare.ops, &*compare.operands) {
                ([op], [left, right]) => Some(Comparison {
                    left,
                    op: *op,
                    right,
                }),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Chooses the subject of the chain and parses every condition against it: one [`Findings`] per
/// condition, `None` for a condition that does not fit. The subject is the left or the right
/// operand of the first comparison, whichever lets more leading conditions fit (the left one when
/// equal). `None` when not even the first condition fits.
fn parse_arms(stmt: &StmtIf, source: &str) -> Option<(String, Vec<Option<Findings>>)> {
    let comparisons: Vec<Option<Vec<Comparison<'_>>>> =
        conditions(stmt).into_iter().map(comparisons_of).collect();
    let first = comparisons.first()?.as_ref()?.first()?;
    let candidates = [dotted_text(first.left), dotted_text(first.right)];
    let mut best: Option<(String, Vec<Option<Findings>>)> = None;
    for (index, candidate) in candidates.iter().enumerate() {
        let Some(subject) = candidate else { continue };
        if candidates[..index].contains(candidate) {
            continue;
        }
        let parsed = parse_conditions(&comparisons, subject, source);
        let best_len = best.as_ref().map_or(0, |(_, found)| fitting_len(found));
        if fitting_len(&parsed) > best_len {
            best = Some((subject.clone(), parsed));
        }
    }
    best
}

/// How many conditions, from the first, fit.
fn fitting_len(parsed: &[Option<Findings>]) -> usize {
    parsed
        .iter()
        .take_while(|findings| findings.is_some())
        .count()
}

/// Parses the comparisons of each condition against `subject`, in source order; `None` for a
/// condition that does not fit.
fn parse_conditions(
    comparisons: &[Option<Vec<Comparison<'_>>>],
    subject: &str,
    source: &str,
) -> Vec<Option<Findings>> {
    comparisons
        .iter()
        .map(|condition| {
            let mut findings = Findings::default();
            let fits = condition.as_ref()?.iter().all(|comparison| {
                parse_comparison(comparison, subject, source, &mut findings).is_some()
            });
            fits.then_some(findings)
        })
        .collect()
}

fn is_subject(expr: &Expr, subject: &str) -> bool {
    dotted_text(expr).is_some_and(|text| text == subject)
}

fn parse_comparison(
    comparison: &Comparison<'_>,
    subject: &str,
    source: &str,
    findings: &mut Findings,
) -> Option<()> {
    let (left, op, right) = (comparison.left, comparison.op, comparison.right);
    match op {
        CmpOp::Eq => {
            let value = if is_subject(left, subject) {
                right
            } else if is_subject(right, subject) {
                left
            } else {
                return None;
            };
            let (pattern, key) = value_pattern(value, source)?;
            findings.equals_singleton |= pattern.kind == PatternKind::Singleton;
            findings.literal_compared_first |=
                !is_subject(left, subject) && answers_for_a_subclass(&key);
            findings.patterns.push((pattern, key));
        }
        CmpOp::Is => {
            let value = if is_subject(left, subject) {
                right
            } else if is_subject(right, subject) {
                left
            } else {
                return None;
            };
            findings.patterns.push(singleton_pattern(value)?);
        }
        CmpOp::In => {
            if !is_subject(left, subject) {
                return None;
            }
            let elts = match right {
                Expr::Tuple(tuple) => &tuple.elts,
                Expr::List(list) => &list.elts,
                Expr::Set(set) => {
                    findings.set_membership = true;
                    &set.elts
                }
                _ => return None,
            };
            if elts.is_empty() {
                return None;
            }
            for element in elts {
                let found = literal_pattern(element, source).or_else(|| {
                    let singleton = singleton_pattern(element)?;
                    findings.singleton_in_membership = true;
                    Some(singleton)
                })?;
                findings.literal_compared_first |= answers_for_a_subclass(&found.1);
                findings.patterns.push(found);
            }
        }
        _ => return None,
    }
    Some(())
}

/// Whether a value compared first (`value == subject`) may answer for a subclass subject itself:
/// float and complex literals and dotted names do, int, str and bytes literals do not.
fn answers_for_a_subclass(key: &ValueKey) -> bool {
    matches!(
        key,
        ValueKey::Float(_) | ValueKey::Complex(_) | ValueKey::Dotted(_)
    )
}

/// The pattern of a value compared with `==`: a literal, a dotted name or a singleton.
fn value_pattern(value: &Expr, source: &str) -> Option<(CasePattern, ValueKey)> {
    if let Some(found) = literal_pattern(value, source) {
        return Some(found);
    }
    if let Some(found) = singleton_pattern(value) {
        return Some(found);
    }
    // A bare name is a capture pattern in `case`, so only a dotted name (2+ parts) is a value.
    match (value, dotted_text(value)) {
        (Expr::Attribute(_), Some(text)) => Some((
            CasePattern {
                range: value.range(),
                canonical: Some(text.clone()),
                kind: PatternKind::Value,
            },
            ValueKey::Dotted(text),
        )),
        _ => None,
    }
}

fn singleton_pattern(value: &Expr) -> Option<(CasePattern, ValueKey)> {
    let name = match value {
        Expr::NoneLiteral(_) => "None",
        Expr::BooleanLiteral(literal) if literal.value => "True",
        Expr::BooleanLiteral(_) => "False",
        _ => return None,
    };
    Some((
        CasePattern {
            range: value.range(),
            canonical: None,
            kind: PatternKind::Singleton,
        },
        ValueKey::Singleton(name),
    ))
}

/// A number (optionally negative), string or bytes literal. Not an f-string, not `+1`.
fn literal_pattern(value: &Expr, source: &str) -> Option<(CasePattern, ValueKey)> {
    let key = match value {
        Expr::NumberLiteral(number) => number_key(&number.value, false, number.range, source),
        Expr::UnaryOp(unary) if unary.op == UnaryOp::USub => {
            let Expr::NumberLiteral(number) = &*unary.operand else {
                return None;
            };
            // `-(2)` is not a pattern: only whitespace may separate the sign from the number.
            let between = TextRange::new(unary.range.start() + TextSize::of('-'), number.start());
            if !source[between].trim().is_empty() || number.end() != unary.range.end() {
                return None;
            }
            number_key(&number.value, true, number.range, source)
        }
        Expr::StringLiteral(string) => ValueKey::Str(string.value.to_str().to_string()),
        Expr::BytesLiteral(bytes) => ValueKey::Bytes(bytes.value.bytes().collect()),
        _ => return None,
    };
    Some((
        CasePattern {
            range: value.range(),
            canonical: None,
            kind: PatternKind::Literal,
        },
        key,
    ))
}

fn number_key(number: &Number, negative: bool, range: TextRange, source: &str) -> ValueKey {
    let sign = if negative { "-" } else { "" };
    match number {
        Number::Int(int) => {
            let digits = int.to_string();
            ValueKey::Int {
                negative: negative && digits != "0",
                digits,
            }
        }
        Number::Float(_) => ValueKey::Float(format!("{sign}{}", &source[range])),
        Number::Complex { .. } => ValueKey::Complex(format!("{sign}{}", &source[range])),
    }
}

/// Assembles the arms (headers and bodies) of the conditions parsed, which are the whole chain or
/// its prefix, and decides the verdict. `remainder` holds the patterns of the arms of the rest of a
/// partial chain that fit the rule: a value of the prefix compared again there is a duplicate.
fn build_chain(
    stmt: &StmtIf,
    subject: &str,
    parsed: Vec<Findings>,
    remainder: Vec<(CasePattern, ValueKey)>,
    source: &str,
    comment_ranges: &CommentRanges,
) -> Option<IfChain> {
    let (counts, findings) = Findings::merge(parsed);
    let (patterns, keys): (Vec<CasePattern>, Vec<ValueKey>) = findings.patterns.into_iter().unzip();
    let mut remaining = patterns.into_iter();
    let per_condition = counts
        .into_iter()
        .map(|count| remaining.by_ref().take(count).collect())
        .collect();
    let (arms, text_bail_out) = match_chain::arms(stmt, per_condition, source, comment_ranges)?;

    let mut seen = HashSet::new();
    let duplicate = arms
        .iter()
        .flat_map(|arm| &arm.patterns)
        .zip(&keys)
        .find_map(|(pattern, key)| (!seen.insert(key)).then(|| source[pattern.range].to_string()))
        .or_else(|| {
            remainder.iter().find_map(|(pattern, key)| {
                seen.contains(key)
                    .then(|| source[pattern.range].to_string())
            })
        });
    let verdict = if let Some(value) = duplicate {
        Verdict::NoFix(NoFixReason::DuplicatePattern(value))
    } else if findings.equals_singleton {
        Verdict::NoFix(NoFixReason::EqualsSingleton)
    } else if findings.singleton_in_membership {
        Verdict::NoFix(NoFixReason::SingletonInMembership)
    } else if let Some(bail_out) = text_bail_out {
        Verdict::NoFix(match bail_out {
            TextBailOut::CommentInHeader => NoFixReason::CommentInHeader,
            TextBailOut::MultiLineString => NoFixReason::MultiLineString,
            TextBailOut::LineContinuation => NoFixReason::LineContinuation,
            TextBailOut::BodyOnHeaderLine => NoFixReason::BodyOnHeaderLine,
        })
    } else if findings.set_membership {
        Verdict::NoFix(NoFixReason::SetMembership)
    } else if findings.literal_compared_first {
        Verdict::NoFix(NoFixReason::LiteralComparedFirst)
    } else {
        Verdict::Fixable
    };
    Some(IfChain {
        subject: subject.to_string(),
        arms,
        keys,
        verdict,
    })
}

#[cfg(test)]
mod dispatch_tests;

#[cfg(test)]
mod partial_tests;

#[cfg(test)]
mod subject_tests;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use insta::assert_snapshot;
    use knar_diagnostics::{Applicability, Diagnostic, DiagnosticKind, Edit};
    use knar_python::ast::Stmt;
    use knar_python::parser::parse_module;
    use knar_python::trivia::CommentRanges;

    use super::PatternKind::{Literal, Singleton, Value};
    use super::{IfChain, NoFixReason, PatternKind, Verdict, analyze};
    use crate::{
        ChainOptions, FixResult, LinterSettings, PythonVersion, Rule, RuleOptions, SourceMap,
        fix_source, lint_source,
    };

    // Helpers

    const FIXTURE: &str = include_str!("../../../../resources/test/fixtures/KNR001.py");

    /// Analyzes the first statement of `source`, which must be an `if`.
    fn analyze_source(source: &str) -> Option<IfChain> {
        let parsed = parse_module(source).expect("the test source is valid Python");
        let comment_ranges = CommentRanges::from(parsed.tokens());
        let Some(Stmt::If(stmt_if)) = parsed.syntax().body.first() else {
            panic!("the test source starts with an `if` statement");
        };
        analyze(stmt_if, source, &comment_ranges)
    }

    /// Analyzes the `if` that is the first statement of the body of the first `if` of `source`.
    fn analyze_nested(source: &str) -> Option<IfChain> {
        let parsed = parse_module(source).expect("the test source is valid Python");
        let comment_ranges = CommentRanges::from(parsed.tokens());
        let Some(Stmt::If(outer)) = parsed.syntax().body.first() else {
            panic!("the test source starts with an `if` statement");
        };
        let Some(Stmt::If(inner)) = outer.body.first() else {
            panic!("the first body statement is an `if` statement");
        };
        analyze(inner, source, &comment_ranges)
    }

    fn expect_chain(source: &str) -> IfChain {
        analyze_source(source).unwrap_or_else(|| panic!("a chain is expected in:\n{source}"))
    }

    fn assert_not_reported(source: &str) {
        assert_eq!(analyze_source(source), None, "not reported:\n{source}");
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

    /// A chain of three arms whose first condition is `first`.
    fn with_filler(first: &str) -> String {
        chain(&[first, "status == 7001", "status == 7002"])
    }

    /// The pattern texts and kinds of every arm.
    fn arm_patterns<'a>(source: &'a str, chain: &IfChain) -> Vec<Vec<(&'a str, PatternKind)>> {
        chain
            .arms
            .iter()
            .map(|arm| {
                arm.patterns
                    .iter()
                    .map(|pattern| (&source[pattern.range], pattern.kind))
                    .collect()
            })
            .collect()
    }

    fn duplicate(text: &str) -> Verdict {
        Verdict::NoFix(NoFixReason::DuplicatePattern(text.to_string()))
    }

    fn lint(source: &str) -> Vec<Diagnostic> {
        lint_source(Path::new("a.py"), source, &LinterSettings::default())
    }

    fn rule_diagnostics(source: &str) -> Vec<Diagnostic> {
        let diagnostics = lint(source);
        assert!(
            diagnostics
                .iter()
                .all(|d| d.kind == DiagnosticKind::Rule(Rule::IfChainToMatch.code())),
            "only KNR001 diagnostics are expected, got {diagnostics:?}"
        );
        diagnostics
    }

    const BASE_MESSAGE: &str = "Convert `if`/`elif` chain on `status` to `match`";

    // Trigger shapes: the chain is reported and fixable

    #[test]
    fn equality_with_a_literal_is_a_literal_pattern() {
        let values = [
            "200",
            "-2",
            "-2.5",
            "2.5",
            "1e3",
            "1j",
            "2.5j",
            "0x1F",
            "1_000",
            "\"a\"",
            "'a'",
            "b\"x\"",
            "\"a\" \"b\"",
            "'a' \"b\"",
        ];
        for value in values {
            let source = with_filler(&format!("status == {value}"));
            let found = expect_chain(&source);
            assert_eq!(found.subject, "status", "{value}");
            assert_eq!(found.verdict, Verdict::Fixable, "{value}");
            assert_eq!(
                arm_patterns(&source, &found),
                vec![
                    vec![(value, Literal)],
                    vec![("7001", Literal)],
                    vec![("7002", Literal)]
                ],
                "{value}"
            );
        }
    }

    #[test]
    fn equality_with_a_dotted_name_is_a_value_pattern() {
        for value in ["Color.RED", "mod.Color.RED"] {
            let source = with_filler(&format!("status == {value}"));
            let found = expect_chain(&source);
            assert_eq!(found.verdict, Verdict::Fixable, "{value}");
            assert_eq!(
                arm_patterns(&source, &found)[0],
                vec![(value, Value)],
                "{value}"
            );
        }
    }

    #[test]
    fn is_with_a_singleton_is_a_fixable_singleton_pattern() {
        let source = chain(&["status is None", "status is True", "status is False"]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "status");
        assert_eq!(found.verdict, Verdict::Fixable);
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("None", Singleton)],
                vec![("True", Singleton)],
                vec![("False", Singleton)]
            ]
        );
    }

    #[test]
    fn a_flipped_is_with_a_singleton_is_a_fixable_singleton_pattern() {
        let source = chain(&["None is status", "True is status", "status is False"]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "status");
        assert_eq!(found.verdict, Verdict::Fixable);
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("None", Singleton)],
                vec![("True", Singleton)],
                vec![("False", Singleton)]
            ]
        );
    }

    #[test]
    fn membership_in_a_tuple_list_or_set_gives_one_pattern_per_item() {
        let source = chain(&["status in (1, 2)", "status in [3, 4]", "status in {5, 6}"]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "status");
        assert_eq!(found.verdict, Verdict::NoFix(NoFixReason::SetMembership));
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("1", Literal), ("2", Literal)],
                vec![("3", Literal), ("4", Literal)],
                vec![("5", Literal), ("6", Literal)]
            ]
        );
    }

    #[test]
    fn membership_in_a_one_item_collection_gives_one_pattern() {
        let source = chain(&["status in (1,)", "status in [2]", "status in {3}"]);
        let found = expect_chain(&source);
        assert_eq!(found.verdict, Verdict::NoFix(NoFixReason::SetMembership));
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("1", Literal)],
                vec![("2", Literal)],
                vec![("3", Literal)]
            ]
        );
    }

    #[test]
    fn membership_items_can_be_any_literal_kind() {
        let source = with_filler("status in (-1, 2.5, 1j, \"a\", b\"b\", \"c\" \"d\")");
        let found = expect_chain(&source);
        assert_eq!(
            found.verdict,
            Verdict::NoFix(NoFixReason::LiteralComparedFirst)
        );
        assert_eq!(
            arm_patterns(&source, &found)[0],
            vec![
                ("-1", Literal),
                ("2.5", Literal),
                ("1j", Literal),
                ("\"a\"", Literal),
                ("b\"b\"", Literal),
                ("\"c\" \"d\"", Literal)
            ]
        );
    }

    #[test]
    fn an_or_of_comparisons_gives_one_pattern_per_comparison() {
        let source = chain(&[
            "status == 404 or status == 410",
            "status == 1 or status == 2 or status == 3",
            "status == 4",
        ]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "status");
        assert_eq!(found.verdict, Verdict::Fixable);
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("404", Literal), ("410", Literal)],
                vec![("1", Literal), ("2", Literal), ("3", Literal)],
                vec![("4", Literal)]
            ]
        );
    }

    #[test]
    fn a_nested_or_is_flattened_in_source_order() {
        let source = with_filler("(status == 1 or status == 2) or status == 3");
        let found = expect_chain(&source);
        assert_eq!(found.verdict, Verdict::Fixable);
        assert_eq!(
            arm_patterns(&source, &found)[0],
            vec![("1", Literal), ("2", Literal), ("3", Literal)]
        );
    }

    #[test]
    fn an_or_can_mix_equality_membership_and_is() {
        let source = with_filler("status == 1 or status in (2, 3) or status is None");
        let found = expect_chain(&source);
        assert_eq!(found.verdict, Verdict::Fixable);
        assert_eq!(
            arm_patterns(&source, &found)[0],
            vec![
                ("1", Literal),
                ("2", Literal),
                ("3", Literal),
                ("None", Singleton)
            ]
        );
    }

    #[test]
    fn a_flipped_comparison_is_normalised() {
        let source = chain(&["1 == status", "Color.RED == status", "-2.5 == status"]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "status");
        assert_eq!(
            found.verdict,
            Verdict::NoFix(NoFixReason::LiteralComparedFirst)
        );
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("1", Literal)],
                vec![("Color.RED", Value)],
                vec![("-2.5", Literal)]
            ]
        );
    }

    #[test]
    fn flipped_and_unflipped_comparisons_mix_within_one_chain() {
        let source = chain(&["status == 1", "2 == status", "3 == status or status == 4"]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "status");
        assert_eq!(found.verdict, Verdict::Fixable);
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("1", Literal)],
                vec![("2", Literal)],
                vec![("3", Literal), ("4", Literal)]
            ]
        );
    }

    #[test]
    fn an_attribute_chain_is_a_subject() {
        let source = chain(&["obj.kind == 1", "obj.kind == 2", "obj.kind in (3, 4)"]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "obj.kind");
        assert_eq!(found.verdict, Verdict::Fixable);
    }

    #[test]
    fn a_long_attribute_chain_is_a_subject() {
        let source = chain(&["a.b.c == 1", "a.b.c == 2", "a.b.c == 3"]);
        assert_eq!(expect_chain(&source).subject, "a.b.c");
    }

    #[test]
    fn the_subject_is_the_canonical_dotted_text() {
        let source = chain(&["obj . kind == 1", "obj.kind == 2", "obj .kind == 3"]);
        assert_eq!(expect_chain(&source).subject, "obj.kind");
    }

    #[test]
    fn the_left_operand_is_tried_first_as_the_subject() {
        let source = chain(&["a.b == c.d", "a.b == c.e", "a.b == c.f"]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "a.b");
        assert_eq!(found.verdict, Verdict::Fixable);
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("c.d", Value)],
                vec![("c.e", Value)],
                vec![("c.f", Value)]
            ]
        );
    }

    #[test]
    fn the_subject_is_the_operand_present_in_every_comparison() {
        let source = chain(&["a.b == c.d", "c.e == a.b", "a.b == c.f"]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "a.b");
        assert_eq!(
            found.verdict,
            Verdict::NoFix(NoFixReason::LiteralComparedFirst)
        );
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("c.d", Value)],
                vec![("c.e", Value)],
                vec![("c.f", Value)]
            ]
        );
    }

    #[test]
    fn the_subject_is_the_operand_present_in_every_comparison_with_a_flipped_literal() {
        let source = chain(&["a.b == c.d", "1 == a.b", "a.b == c.f"]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "a.b");
        assert_eq!(found.verdict, Verdict::Fixable);
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("c.d", Value)],
                vec![("1", Literal)],
                vec![("c.f", Value)]
            ]
        );
    }

    #[test]
    fn a_dotted_name_on_the_left_is_not_the_subject_when_the_name_is_on_the_right() {
        let source = chain(&[
            "Color.RED == status",
            "Color.GREEN == status",
            "status == 3",
        ]);
        let found = expect_chain(&source);
        assert_eq!(found.subject, "status");
        assert_eq!(
            arm_patterns(&source, &found),
            vec![
                vec![("Color.RED", Value)],
                vec![("Color.GREEN", Value)],
                vec![("3", Literal)]
            ]
        );
    }

    #[test]
    fn exactly_three_arms_with_an_else_are_enough() {
        let source = with_else(chain(&["status == 1", "status == 2"]));
        let found = expect_chain(&source);
        assert_eq!(found.arms.len(), 3);
        assert_eq!(found.verdict, Verdict::Fixable);
        assert_eq!(
            arm_patterns(&source, &found),
            vec![vec![("1", Literal)], vec![("2", Literal)], vec![]]
        );
    }

    #[test]
    fn exactly_three_arms_without_an_else_are_enough() {
        let source = chain(&["status == 1", "status == 2", "status == 3"]);
        let found = expect_chain(&source);
        assert_eq!(found.arms.len(), 3);
        assert_eq!(found.verdict, Verdict::Fixable);
    }

    #[test]
    fn a_long_chain_keeps_every_arm_in_source_order() {
        let conditions: Vec<String> = (1..=12).map(|n| format!("status == {n}")).collect();
        let refs: Vec<&str> = conditions.iter().map(String::as_str).collect();
        let source = with_else(chain(&refs));
        let found = expect_chain(&source);
        assert_eq!(found.arms.len(), 13);
        let patterns = arm_patterns(&source, &found);
        for (index, arm) in patterns.iter().take(12).enumerate() {
            let expected = (index + 1).to_string();
            assert_eq!(arm.len(), 1);
            assert_eq!(arm[0].0, expected);
        }
        assert!(patterns[12].is_empty());
    }

    #[test]
    fn only_the_else_arm_has_no_patterns() {
        let source = with_else(chain(&["status == 1", "status in (2, 3)"]));
        let found = expect_chain(&source);
        let counts: Vec<usize> = found.arms.iter().map(|arm| arm.patterns.len()).collect();
        assert_eq!(counts, vec![1, 2, 0]);
    }

    // Arm ranges

    #[test]
    fn the_header_of_an_arm_runs_from_its_keyword_to_its_colon() {
        let source = "\
if status == 200:
    handle_ok()
    handle_more()
elif status == 404 or status == 410:
    # a comment in a body
    handle_missing()
else:
    fail(status)
";
        let found = expect_chain(source);
        let headers: Vec<&str> = found.arms.iter().map(|arm| &source[arm.header]).collect();
        assert_eq!(
            headers,
            vec![
                "if status == 200:",
                "elif status == 404 or status == 410:",
                "else:"
            ]
        );
    }

    #[test]
    fn the_body_of_an_arm_runs_from_its_first_to_its_last_statement() {
        let source = "\
if status == 200:
    handle_ok()
    handle_more()
elif status == 404 or status == 410:
    # a comment before the first statement
    handle_missing()  # a trailing comment
else:
    fail(status)
";
        let found = expect_chain(source);
        let bodies: Vec<&str> = found.arms.iter().map(|arm| &source[arm.body]).collect();
        assert_eq!(
            bodies,
            vec![
                "handle_ok()\n    handle_more()",
                "handle_missing()",
                "fail(status)"
            ]
        );
    }

    #[test]
    fn one_line_arms_have_a_header_and_a_body() {
        let source = "\
if status == 1: return \"one\"
elif status == 2: return \"two\"
else: return \"other\"
";
        let found = expect_chain(source);
        let headers: Vec<&str> = found.arms.iter().map(|arm| &source[arm.header]).collect();
        let bodies: Vec<&str> = found.arms.iter().map(|arm| &source[arm.body]).collect();
        assert_eq!(
            headers,
            vec!["if status == 1:", "elif status == 2:", "else:"]
        );
        assert_eq!(
            bodies,
            vec!["return \"one\"", "return \"two\"", "return \"other\""]
        );
    }

    #[test]
    fn a_header_ends_at_its_colon_even_when_the_condition_holds_a_colon() {
        let source = chain(&["status == \"a:b\"", "status == 2", "status == 3"]);
        let found = expect_chain(&source);
        assert_eq!(&source[found.arms[0].header], "if status == \"a:b\":");
    }

    #[test]
    fn a_header_can_span_several_lines() {
        let source = "\
if (status == 1 or
        status == 2):
    pass
elif status == 3:
    pass
elif status == 4:
    pass
";
        let found = expect_chain(source);
        assert_eq!(
            &source[found.arms[0].header],
            "if (status == 1 or\n        status == 2):"
        );
        assert_eq!(found.verdict, Verdict::Fixable);
    }

    #[test]
    fn a_header_includes_whitespace_before_its_colon() {
        let source = "\
if status == 1 :
    pass
elif status == 2 :
    pass
else :
    pass
";
        let found = expect_chain(source);
        let headers: Vec<&str> = found.arms.iter().map(|arm| &source[arm.header]).collect();
        assert_eq!(
            headers,
            vec!["if status == 1 :", "elif status == 2 :", "else :"]
        );
    }

    #[test]
    fn comments_after_a_colon_and_in_bodies_keep_the_chain_fixable() {
        let source = "\
if status == 1:  # one
    # a comment in a body
    pass
elif status == 2:  # two
    pass  # trailing
else:  # anything else
    pass
";
        let found = expect_chain(source);
        assert_eq!(found.verdict, Verdict::Fixable);
        let headers: Vec<&str> = found.arms.iter().map(|arm| &source[arm.header]).collect();
        assert_eq!(
            headers,
            vec!["if status == 1:", "elif status == 2:", "else:"]
        );
    }

    // Nested chains

    #[test]
    fn a_chain_nested_in_a_body_is_analyzed_on_its_own() {
        let source = "\
if status == 1:
    if kind == \"a\":
        pass
    elif kind == \"b\":
        pass
    elif kind == \"c\":
        pass
elif status == 2:
    pass
elif status == 3:
    pass
";
        let outer = expect_chain(source);
        assert_eq!(outer.subject, "status");
        assert_eq!(outer.arms.len(), 3);
        assert!(source[outer.arms[0].body].starts_with("if kind == \"a\":"));
        assert!(source[outer.arms[0].body].ends_with("pass"));

        let inner = analyze_nested(source).expect("the nested chain is reported on its own");
        assert_eq!(inner.subject, "kind");
        assert_eq!(inner.arms.len(), 3);
        assert_eq!(
            arm_patterns(source, &inner),
            vec![
                vec![("\"a\"", Literal)],
                vec![("\"b\"", Literal)],
                vec![("\"c\"", Literal)]
            ]
        );
    }

    #[test]
    fn a_short_chain_nested_in_a_reported_chain_does_not_stop_the_outer_one() {
        let source = "\
if status == 1:
    if kind == \"a\":
        pass
    elif kind == \"b\":
        pass
elif status == 2:
    pass
elif status == 3:
    pass
";
        assert!(analyze_source(source).is_some());
        assert_eq!(analyze_nested(source), None);
    }

    // Bail-outs: not reported

    #[test]
    fn fewer_than_three_arms_are_not_reported() {
        assert_not_reported("if status == 1:\n    pass\n");
        assert_not_reported(&chain(&["status == 1", "status == 2"]));
        assert_not_reported(&with_else(chain(&["status == 1"])));
    }

    #[test]
    fn a_subject_that_is_not_a_name_or_an_attribute_chain_is_not_reported() {
        let subjects = [
            "get() == 1",
            "get(status) == 1",
            "status[0] == 1",
            "get().kind == 1",
            "status[0].kind == 1",
            "status.kind() == 1",
            "(status or other) == 1",
            "status + 1 == 1",
            "\"a\".upper() == 1",
            "(value := status) == 1",
            "1 == 1",
            "1 == get()",
        ];
        for condition in subjects {
            assert_not_reported(&chain(&[condition, condition, condition]));
            assert_not_reported(&with_filler(condition));
        }
    }

    #[test]
    fn differing_subjects_are_not_reported() {
        assert_not_reported(&chain(&["status == 1", "other == 2", "status == 3"]));
        assert_not_reported(&chain(&["other == 1", "status == 2", "status == 3"]));
        assert_not_reported(&chain(&["status == 1", "status.kind == 2", "status == 3"]));
        assert_not_reported(&chain(&["a.b == 1", "a.c == 2", "a.b == 3"]));
        assert_not_reported(&chain(&[
            "status == 1 or other == 2",
            "status == 3",
            "status == 4",
        ]));
        assert_not_reported(&chain(&[
            "status in (1, 2)",
            "other in (3, 4)",
            "status == 5",
        ]));
        assert_not_reported(&chain(&["status is None", "other is True", "status == 5"]));
    }

    #[test]
    fn a_bare_name_value_is_not_reported() {
        for bare in ["LIMIT", "limit_value", "_"] {
            let bare_condition = format!("status == {bare}");
            let bare_condition = bare_condition.as_str();
            for conditions in [
                [bare_condition, "status == 2", "status == 3"],
                ["status == 1", bare_condition, "status == 3"],
            ] {
                assert_not_reported(&chain(&conditions));
            }
        }
    }

    #[test]
    fn a_bare_name_value_in_a_flipped_comparison_is_not_reported() {
        assert_not_reported(&chain(&["status == 1", "LIMIT == status", "status == 3"]));
    }

    #[test]
    fn a_bare_name_value_inside_a_membership_or_an_or_is_not_reported() {
        assert_not_reported(&chain(&[
            "status in (1, LIMIT)",
            "status == 2",
            "status == 3",
        ]));
        assert_not_reported(&chain(&["status in [LIMIT]", "status == 2", "status == 3"]));
        assert_not_reported(&chain(&[
            "status == 1 or status == LIMIT",
            "status == 2",
            "status == 3",
        ]));
    }

    #[test]
    fn two_bare_names_are_not_reported() {
        assert_not_reported(&chain(&[
            "status == other",
            "status == other",
            "status == other",
        ]));
    }

    #[test]
    fn a_walrus_a_call_or_another_side_effect_is_not_reported() {
        let conditions = [
            "(value := status) == 1",
            "status == (value := 2)",
            "status == get()",
            "status == 1 or get()",
            "status == 1 or (value := get())",
            "status == await_it()",
            "status in (1, get())",
        ];
        for condition in conditions {
            assert_not_reported(&chain(&["status == 1", condition, "status == 3"]));
            assert_not_reported(&chain(&[condition, "status == 2", "status == 3"]));
        }
    }

    #[test]
    fn a_chain_mixing_supported_and_unsupported_conditions_is_not_reported() {
        let conditions = [
            "status != 2",
            "status not in (2, 3)",
            "status is not None",
            "status < 2",
            "status <= 2",
            "status > 2",
            "status >= 2",
            "status == 2 and other == 3",
            "status == 2 and status == 3",
            "not status == 2",
            "not status",
            "status == 2 == other",
            "status == 2 != 3",
            "1 < status < 3",
            "status",
            "status == 2 or status != 3",
            "status == 2 or status > 3",
            "isinstance(status, int)",
            "status is Color.RED",
            "status is 1",
            "status is other",
            "status is ...",
        ];
        for condition in conditions {
            for conditions in [
                [condition, "status == 5", "status == 6"],
                ["status == 1", condition, "status == 6"],
            ] {
                assert_not_reported(&chain(&conditions));
            }
        }
    }

    #[test]
    fn membership_over_something_other_than_a_literal_display_is_not_reported() {
        let collections = [
            "items",
            "a.b",
            "\"abc\"",
            "b\"abc\"",
            "f\"abc\"",
            "()",
            "[]",
            "set()",
            "range(3)",
            "get()",
            "(1)",
            "{1: 2}",
            "{1: 2, 3: 4}",
            "(1, other)",
            "(1, a.b)",
            "((1, 2), 3)",
            "[[1], 2]",
            "{(1, 2)}",
            "(*items, 1)",
            "[*items]",
            "(1, get())",
            "(1, -other)",
            "[x for x in items]",
        ];
        for collection in collections {
            let condition = format!("status in {collection}");
            let condition = condition.as_str();
            assert_not_reported(&chain(&["status == 1", condition, "status == 3"]));
            assert_not_reported(&chain(&[condition, "status == 2", "status == 3"]));
        }
    }

    #[test]
    fn a_subject_on_the_right_of_membership_is_not_reported() {
        assert_not_reported(&chain(&["1 in status", "2 in status", "3 in status"]));
        assert_not_reported(&chain(&["(1, 2) in status", "status == 2", "status == 3"]));
    }

    #[test]
    fn a_value_that_is_not_a_supported_literal_is_not_reported() {
        let values = [
            "+1",
            "f\"a\"",
            "(1, 2)",
            "[1]",
            "{1}",
            "{1: 2}",
            "...",
            "-other",
            "-\"a\"",
            "1 + 2",
            "~1",
            "get()",
            "other[0]",
            "other.kind()",
            "(lambda: 1)",
            "(1 if other else 2)",
            "(other or 1)",
        ];
        for value in values {
            let condition = format!("status == {value}");
            assert_not_reported(&chain(&["status == 1", condition.as_str(), "status == 3"]));
            let flipped = format!("{value} == status");
            assert_not_reported(&chain(&["status == 1", flipped.as_str(), "status == 3"]));
        }
    }

    // Verdicts: reported with no fix

    #[test]
    fn equality_with_a_singleton_has_no_fix() {
        for singleton in ["None", "True", "False"] {
            for condition in [
                format!("status == {singleton}"),
                format!("{singleton} == status"),
            ] {
                let source = with_filler(&condition);
                let found = expect_chain(&source);
                assert_eq!(found.subject, "status", "{condition}");
                assert_eq!(
                    found.verdict,
                    Verdict::NoFix(NoFixReason::EqualsSingleton),
                    "{condition}"
                );
                assert_eq!(
                    arm_patterns(&source, &found)[0],
                    vec![(singleton, Singleton)],
                    "{condition}"
                );
            }
        }
    }

    #[test]
    fn equality_with_a_singleton_in_an_or_of_the_second_arm_has_no_fix() {
        for conditions in [
            [
                "status == 1",
                "status == 2 or status == True",
                "status == 3",
            ],
            [
                "status == 1",
                "status == 5 or status == False",
                "status in (2, 3)",
            ],
        ] {
            let found = expect_chain(&chain(&conditions));
            assert_eq!(
                found.verdict,
                Verdict::NoFix(NoFixReason::EqualsSingleton),
                "{conditions:?}"
            );
        }
    }

    #[test]
    fn a_singleton_in_a_membership_collection_has_no_fix() {
        let collections = [
            ("(1, None)", "None"),
            ("[True, 2]", "True"),
            ("{False}", "False"),
            ("(None,)", "None"),
        ];
        for (collection, singleton) in collections {
            let source = with_filler(&format!("status in {collection}"));
            let found = expect_chain(&source);
            assert_eq!(
                found.verdict,
                Verdict::NoFix(NoFixReason::SingletonInMembership),
                "{collection}"
            );
            let first_arm = &arm_patterns(&source, &found)[0];
            assert!(
                first_arm.contains(&(singleton, Singleton)),
                "{collection}: {first_arm:?}"
            );
        }
    }

    #[test]
    fn a_comment_between_a_keyword_and_its_colon_has_no_fix() {
        let comment_in_if = "\
if (status == 1  # one
        or status == 2):
    pass
elif status == 3:
    pass
elif status == 4:
    pass
";
        let comment_in_elif = "\
if status == 1:
    pass
elif (  # why two
    status == 2
):
    pass
else:
    pass
";
        let comment_after_the_keyword = "\
if (  # why one
    status == 1
):
    pass
elif status == 2:
    pass
elif status == 3:
    pass
";
        for source in [comment_in_if, comment_in_elif, comment_after_the_keyword] {
            let found = expect_chain(source);
            assert_eq!(
                found.verdict,
                Verdict::NoFix(NoFixReason::CommentInHeader),
                "{source}"
            );
        }
    }

    #[test]
    fn a_repeated_value_has_no_fix_and_names_its_second_occurrence() {
        let source = chain(&["status == 1", "status == 2", "status == 1"]);
        let found = expect_chain(&source);
        assert_eq!(found.verdict, duplicate("1"));
        assert_eq!(arm_patterns(&source, &found).len(), 3);
    }

    #[test]
    fn a_repeated_value_spelled_differently_is_named_as_written_the_second_time() {
        let pairs = [
            ("1", "0x1"),
            ("16", "0x10"),
            ("1000", "1_000"),
            ("5", "0b101"),
            ("-1", "-0x1"),
            ("-1", "-1"),
            ("\"a\"", "'a'"),
            ("\"a\"", "u\"a\""),
            ("\"a\"", "r\"a\""),
            ("\"ab\"", "\"a\" \"b\""),
            ("\"A\"", "\"\\x41\""),
            ("b\"a\"", "b'a'"),
            ("1.0", "1.0"),
            ("1j", "1j"),
            ("Color.RED", "Color.RED"),
            ("mod.Color.RED", "mod.Color.RED"),
        ];
        for (first, second) in pairs {
            let first_condition = format!("status == {first}");
            let second_condition = format!("status == {second}");
            let source = chain(&[
                first_condition.as_str(),
                "status == 7001",
                second_condition.as_str(),
            ]);
            let found = expect_chain(&source);
            assert_eq!(found.verdict, duplicate(second), "{first} then {second}");
        }
    }

    #[test]
    fn a_repeated_singleton_has_no_fix() {
        let source = chain(&["status is None", "status is None", "status is True"]);
        assert_eq!(expect_chain(&source).verdict, duplicate("None"));
    }

    #[test]
    fn a_value_repeated_inside_one_membership_has_no_fix() {
        let source = with_filler("status in (1, 1)");
        let found = expect_chain(&source);
        assert_eq!(found.verdict, duplicate("1"));
        assert_eq!(
            arm_patterns(&source, &found)[0],
            vec![("1", Literal), ("1", Literal)]
        );
    }

    #[test]
    fn a_value_repeated_inside_one_or_has_no_fix() {
        let source = with_filler("status == 1 or status == 1");
        assert_eq!(expect_chain(&source).verdict, duplicate("1"));
    }

    #[test]
    fn a_value_repeated_between_a_membership_and_an_equality_has_no_fix() {
        let source = chain(&["status in (1, 2)", "status == 3", "status == 2"]);
        assert_eq!(expect_chain(&source).verdict, duplicate("2"));
    }

    #[test]
    fn the_first_repeated_value_in_source_order_is_named() {
        let source = chain(&["status == 1", "status == 2", "status == 2", "status == 1"]);
        assert_eq!(expect_chain(&source).verdict, duplicate("2"));
    }

    #[test]
    fn values_of_different_types_are_not_duplicates() {
        let source = chain(&[
            "status == 1",
            "status == 1.0",
            "status == \"1\"",
            "status == b\"1\"",
            "status == 1j",
        ]);
        assert_eq!(expect_chain(&source).verdict, Verdict::Fixable);
        let source = chain(&["status == \"a\"", "status == b\"a\"", "status == 3"]);
        assert_eq!(expect_chain(&source).verdict, Verdict::Fixable);
    }

    #[test]
    fn values_that_differ_are_not_duplicates() {
        let source = chain(&[
            "status == 1",
            "status == -1",
            "status == 1.0",
            "status == 1.00",
            "status == \"a\"",
            "status == \"A\"",
            "status == Color.RED",
            "status == Color.GREEN",
            "status == mod.Color.RED",
            "status is None",
            "status is True",
        ]);
        assert_eq!(expect_chain(&source).verdict, Verdict::Fixable);
    }

    // Verdicts that depend on which type the compared value may be

    /// Chains of three arms where `condition` is the arm at each position in turn.
    fn with_condition_at_every_position(condition: &str) -> Vec<String> {
        let others = ["status == 7001", "status == 7002"];
        (0..3)
            .map(|position| {
                let mut conditions = others.to_vec();
                conditions.insert(position, condition);
                chain(&conditions)
            })
            .collect()
    }

    /// Chains of three arms where `condition` is the first or the second arm. A later arm that
    /// makes the whole chain display-only ends a prefix of two arms and is a partial chain.
    fn with_condition_in_the_first_two_positions(condition: &str) -> Vec<String> {
        with_condition_at_every_position(condition)
            .into_iter()
            .take(2)
            .collect()
    }

    #[test]
    fn a_set_membership_in_the_first_two_arms_has_no_fix() {
        for condition in [
            "status in {1, 2}",
            "status in {1}",
            "status in {\"a\", b\"b\"}",
        ] {
            for source in with_condition_in_the_first_two_positions(condition) {
                assert_eq!(
                    expect_chain(&source).verdict,
                    Verdict::NoFix(NoFixReason::SetMembership),
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn a_set_membership_inside_an_or_has_no_fix() {
        let source = chain(&[
            "status == 1",
            "status == 2 or status in {3, 4}",
            "status == 5",
        ]);
        assert_eq!(
            expect_chain(&source).verdict,
            Verdict::NoFix(NoFixReason::SetMembership)
        );
    }

    #[test]
    fn a_flipped_float_complex_or_dotted_name_in_the_first_two_arms_has_no_fix() {
        let values = [
            "1.5",
            "-2.5",
            "1e3",
            "1j",
            "-2j",
            "2.5j",
            "Color.RED",
            "mod.Color.RED",
        ];
        for value in values {
            for source in with_condition_in_the_first_two_positions(&format!("{value} == status")) {
                assert_eq!(
                    expect_chain(&source).verdict,
                    Verdict::NoFix(NoFixReason::LiteralComparedFirst),
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn a_flipped_float_inside_an_or_has_no_fix() {
        let source = chain(&["status == 1", "status == 2 or 1.5 == status", "status == 5"]);
        assert_eq!(
            expect_chain(&source).verdict,
            Verdict::NoFix(NoFixReason::LiteralComparedFirst)
        );
    }

    #[test]
    fn a_float_or_complex_item_in_a_tuple_or_list_membership_in_the_first_two_arms_has_no_fix() {
        let conditions = [
            "status in (1.5, 2)",
            "status in (1, 2.5)",
            "status in (1.5,)",
            "status in [-2.5, 3]",
            "status in [-1j]",
            "status in [1, 2, 3j]",
            "status in (\"a\", 1e3)",
        ];
        for condition in conditions {
            for source in with_condition_in_the_first_two_positions(condition) {
                assert_eq!(
                    expect_chain(&source).verdict,
                    Verdict::NoFix(NoFixReason::LiteralComparedFirst),
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn a_flipped_int_str_or_bytes_literal_is_fixable() {
        let values = [
            "1",
            "-1",
            "0x10",
            "1_000",
            "\"a\"",
            "'a'",
            "\"a\" \"b\"",
            "b\"a\"",
            "b\"a\" b\"b\"",
        ];
        for value in values {
            for source in with_condition_at_every_position(&format!("{value} == status")) {
                assert_eq!(expect_chain(&source).verdict, Verdict::Fixable, "{source}");
            }
        }
    }

    #[test]
    fn a_float_complex_or_dotted_name_compared_after_the_subject_is_fixable() {
        let values = [
            "1.5",
            "-2.5",
            "1e3",
            "1j",
            "-2j",
            "Color.RED",
            "mod.Color.RED",
        ];
        for value in values {
            for source in with_condition_at_every_position(&format!("status == {value}")) {
                assert_eq!(expect_chain(&source).verdict, Verdict::Fixable, "{source}");
            }
        }
    }

    #[test]
    fn int_str_and_bytes_items_in_a_tuple_or_list_membership_are_fixable() {
        let conditions = [
            "status in (1, 2)",
            "status in [-1, 2]",
            "status in (\"a\", \"b\" \"c\")",
            "status in [b\"a\", b\"b\"]",
            "status in (1, \"a\", b\"a\")",
            "status in (1,)",
        ];
        for condition in conditions {
            for source in with_condition_at_every_position(condition) {
                assert_eq!(expect_chain(&source).verdict, Verdict::Fixable, "{source}");
            }
        }
    }

    // Verdict precedence: the first reason in the enum order wins

    #[test]
    fn a_duplicate_wins_over_equality_with_a_singleton() {
        let source = chain(&["status == None", "status == None", "status == 1"]);
        assert_eq!(expect_chain(&source).verdict, duplicate("None"));
        let source = chain(&["status is None", "status == None", "status == 1"]);
        assert_eq!(expect_chain(&source).verdict, duplicate("None"));
    }

    #[test]
    fn a_duplicate_wins_over_a_singleton_in_a_membership() {
        let source = chain(&["status in (1, None)", "status == 1", "status == 2"]);
        assert_eq!(expect_chain(&source).verdict, duplicate("1"));
    }

    #[test]
    fn a_duplicate_wins_over_a_comment_in_a_header() {
        let source = "\
if (status == 1  # one
        or status == 2):
    pass
elif status == 3:
    pass
elif status == 1:
    pass
";
        assert_eq!(expect_chain(source).verdict, duplicate("1"));
    }

    #[test]
    fn equality_with_a_singleton_wins_over_a_singleton_in_a_membership() {
        let source = chain(&["status == None", "status in (1, True)", "status == 2"]);
        assert_eq!(
            expect_chain(&source).verdict,
            Verdict::NoFix(NoFixReason::EqualsSingleton)
        );
        let source = chain(&["status in (1, True)", "status == 2", "status == None"]);
        assert_eq!(
            expect_chain(&source).verdict,
            Verdict::NoFix(NoFixReason::EqualsSingleton)
        );
    }

    #[test]
    fn equality_with_a_singleton_wins_over_a_comment_in_a_header() {
        let source = "\
if (status == 1  # one
        or status == 2):
    pass
elif status == None:
    pass
elif status == 4:
    pass
";
        assert_eq!(
            expect_chain(source).verdict,
            Verdict::NoFix(NoFixReason::EqualsSingleton)
        );
    }

    #[test]
    fn a_singleton_in_a_membership_wins_over_a_comment_in_a_header() {
        let source = "\
if (status == 1  # one
        or status == 2):
    pass
elif status in (3, None):
    pass
elif status == 4:
    pass
";
        assert_eq!(
            expect_chain(source).verdict,
            Verdict::NoFix(NoFixReason::SingletonInMembership)
        );
    }

    #[test]
    fn with_every_reason_present_the_duplicate_wins() {
        let source = "\
if (status == 1  # one
        or status == 2):
    pass
elif status == None:
    pass
elif status in (3, True):
    pass
elif status == 2:
    pass
";
        assert_eq!(expect_chain(source).verdict, duplicate("2"));
    }

    // Diagnostics through lint_source

    #[test]
    fn a_chain_is_reported_with_the_base_message() {
        let source = chain(&["status == 200", "status == 404", "status == 500"]);
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
        let diagnostic = &diagnostics[0];
        assert_eq!(
            diagnostic.kind,
            DiagnosticKind::Rule(Rule::IfChainToMatch.code())
        );
        assert_eq!(diagnostic.message, BASE_MESSAGE);
        let fix = diagnostic.fix.as_ref().expect("a fix is expected");
        assert_eq!(fix.applicability(), Applicability::Safe);
        assert_parses(&apply_fix(&source, diagnostic));
    }

    #[test]
    fn the_message_names_an_attribute_subject() {
        let source = chain(&["self.kind == 1", "self.kind == 2", "self.kind == 3"]);
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            diagnostics[0].message,
            "Convert `if`/`elif` chain on `self.kind` to `match`"
        );
    }

    #[test]
    fn a_duplicate_is_reported_with_the_duplicate_message() {
        let source = chain(&["status == 200", "status == 404", "status == 0xC8"]);
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
        assert_eq!(
            diagnostics[0].message,
            "Convert `if`/`elif` chain on `status` to `match`; `0xC8` is compared more than once"
        );
        let fix = diagnostics[0].fix.as_ref().expect("a fix is expected");
        assert_eq!(fix.applicability(), Applicability::DisplayOnly);
        assert_parses(&apply_fix(&source, &diagnostics[0]));
    }

    #[test]
    fn the_other_no_fix_verdicts_use_the_base_message_and_carry_a_display_only_fix() {
        let sources = [
            chain(&["status == None", "status == 2", "status == 3"]),
            chain(&["status == True", "status == 2", "status == 3"]),
            chain(&["status == False", "status == 2", "status == 3"]),
            chain(&["status in (1, None)", "status == 2", "status == 3"]),
        ];
        for source in sources {
            let diagnostics = rule_diagnostics(&source);
            assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
            assert_eq!(diagnostics[0].message, BASE_MESSAGE, "{source}");
            let fix = diagnostics[0]
                .fix
                .as_ref()
                .unwrap_or_else(|| panic!("a fix is expected for:\n{source}"));
            assert_eq!(fix.applicability(), Applicability::DisplayOnly, "{source}");
            assert_parses(&apply_fix(&source, &diagnostics[0]));
        }
    }

    #[test]
    fn a_set_or_a_value_that_may_answer_for_a_subclass_is_reported_with_a_display_only_fix() {
        let sources = [
            chain(&["status in {1, 2}", "status == 3", "status == 4"]),
            chain(&["status == 1", "status in {2, 3}", "status == 4"]),
            chain(&["status == 1", "status in {3}", "status == 4"]),
            chain(&["1.5 == status", "status == 2", "status == 3"]),
            chain(&["status == 1", "-2.5 == status", "status == 3"]),
            chain(&["1j == status", "status == 2", "status == 3"]),
            chain(&["Color.RED == status", "status == 2", "status == 3"]),
            chain(&["status == 1", "mod.Color.RED == status", "status == 3"]),
            chain(&["status in (1.5, 2)", "status == 3", "status == 4"]),
            chain(&["status == 1", "status in [-1j]", "status == 4"]),
        ];
        for source in sources {
            let diagnostics = rule_diagnostics(&source);
            assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
            assert_eq!(diagnostics[0].message, BASE_MESSAGE, "{source}");
            let fix = diagnostics[0]
                .fix
                .as_ref()
                .unwrap_or_else(|| panic!("a fix is expected for:\n{source}"));
            assert_eq!(fix.applicability(), Applicability::DisplayOnly, "{source}");
            assert!(!fix.edits().is_empty(), "the rewrite is attached: {source}");
            let fixed = apply_fix(&source, &diagnostics[0]);
            assert!(fixed.contains("match status:\n"), "{fixed}");
            assert_parses(&fixed);
        }
    }

    #[test]
    fn a_flipped_literal_that_cannot_answer_for_a_subclass_keeps_its_safe_fix() {
        let sources = [
            chain(&["1 == status", "status == 2", "status == 3"]),
            chain(&["status == 1", "-3 == status", "status == 3"]),
            chain(&["status == 1", "status == 2", "\"a\" == status"]),
            chain(&["\"a\" \"b\" == status", "status == 2", "status == 3"]),
            chain(&["b\"a\" == status", "status == 2", "status == 3"]),
            chain(&["status == 1.5", "status == 2", "status == Color.RED"]),
            chain(&["status == 1j", "status == mod.Color.RED", "status == 3"]),
            chain(&[
                "status in (1, 2)",
                "status in [\"a\", b\"b\"]",
                "status == 3",
            ]),
        ];
        for source in sources {
            let diagnostics = rule_diagnostics(&source);
            assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
            let fix = diagnostics[0]
                .fix
                .as_ref()
                .unwrap_or_else(|| panic!("a fix is expected for:\n{source}"));
            assert_eq!(fix.applicability(), Applicability::Safe, "{source}");
            assert_parses(&apply_fix(&source, &diagnostics[0]));
        }
    }

    #[test]
    fn a_comment_in_a_header_is_reported_with_the_base_message_and_no_fix() {
        let source = "\
if (status == 1  # one
        or status == 2):
    pass
elif status == 3:
    pass
elif status == 4:
    pass
";
        assert_reported_without_a_fix(source);
        assert_eq!(rule_diagnostics(source)[0].message, BASE_MESSAGE);
    }

    #[test]
    fn the_diagnostic_covers_the_if_through_its_first_colon() {
        let source = chain(&["status == 200", "status == 404", "status == 500"]);
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(&source[diagnostics[0].range], "if status == 200:");
        let map = SourceMap::new(&source);
        let start = map.location(diagnostics[0].range.start());
        let end = map.location(diagnostics[0].range.end());
        assert_eq!((start.row, start.column), (1, 1));
        assert_eq!((end.row, end.column), (1, 18));
    }

    #[test]
    fn the_diagnostic_range_of_an_indented_chain_starts_at_its_if() {
        let source = "\
def f(status):
    if status == 1:
        return 1
    elif status == 2:
        return 2
    elif status == 3:
        return 3
";
        let diagnostics = rule_diagnostics(source);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(&source[diagnostics[0].range], "if status == 1:");
        let map = SourceMap::new(source);
        let start = map.location(diagnostics[0].range.start());
        assert_eq!((start.row, start.column), (2, 5));
    }

    #[test]
    fn the_diagnostic_range_of_a_multi_line_header_ends_at_the_colon() {
        let source = "\
if (status == 1 or
        status == 2):
    pass
elif status == 3:
    pass
elif status == 4:
    pass
";
        let diagnostics = rule_diagnostics(source);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            &source[diagnostics[0].range],
            "if (status == 1 or\n        status == 2):"
        );
    }

    #[test]
    fn the_diagnostic_range_ends_at_the_colon_not_at_a_colon_inside_a_string() {
        let source = chain(&["status == \"a:b\"", "status == 2", "status == 3"]);
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(&source[diagnostics[0].range], "if status == \"a:b\":");
    }

    #[test]
    fn a_long_chain_is_reported_once_on_its_if() {
        let conditions: Vec<String> = (1..=12).map(|n| format!("status == {n}")).collect();
        let refs: Vec<&str> = conditions.iter().map(String::as_str).collect();
        let source = with_else(chain(&refs));
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
        let map = SourceMap::new(&source);
        assert_eq!(map.location(diagnostics[0].range.start()).row, 1);
    }

    #[test]
    fn a_chain_nested_in_a_chain_is_reported_on_both() {
        let source = "\
if status == 1:
    if kind == \"a\":
        pass
    elif kind == \"b\":
        pass
    elif kind == \"c\":
        pass
elif status == 2:
    pass
elif status == 3:
    pass
";
        let diagnostics = rule_diagnostics(source);
        assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
        let map = SourceMap::new(source);
        let rows: Vec<usize> = diagnostics
            .iter()
            .map(|d| map.location(d.range.start()).row)
            .collect();
        assert_eq!(rows, vec![1, 2]);
        assert_eq!(diagnostics[0].message, BASE_MESSAGE);
        assert_eq!(
            diagnostics[1].message,
            "Convert `if`/`elif` chain on `kind` to `match`"
        );
    }

    #[test]
    fn a_chain_in_the_else_branch_is_reported_on_both() {
        let source = "\
if status == 1:
    pass
elif status == 2:
    pass
else:
    if status == 3:
        pass
    elif status == 4:
        pass
    elif status == 5:
        pass
";
        let diagnostics = rule_diagnostics(source);
        assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
    }

    #[test]
    fn two_separate_chains_are_each_reported_once_in_order() {
        let source = format!(
            "{}x = 1\n{}",
            chain(&["status == 1", "status == 2", "status == 3"]),
            chain(&["kind == 1", "kind == 2", "kind == 3"])
        );
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
        let starts: Vec<_> = diagnostics.iter().map(|d| d.range.start()).collect();
        assert!(starts[0] < starts[1]);
    }

    #[test]
    fn a_chain_that_is_not_reported_gives_no_diagnostic() {
        let source = chain(&["status == 1", "status == LIMIT", "status == 3"]);
        assert!(lint(&source).is_empty());
        let source = chain(&["status == 1", "status == 2"]);
        assert!(lint(&source).is_empty());
    }

    // The fix

    const FIX_MESSAGE: &str = "Convert to `match`";

    /// A test source written as a raw string that starts on the line after the opening quotes.
    fn text(raw: &str) -> String {
        raw.strip_prefix('\n').unwrap_or(raw).to_string()
    }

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

    /// Checks the fix of the `index`-th diagnostic: its applicability, and the source after
    /// its edit, which must parse.
    fn assert_rewrite_at(source: &str, index: usize, applicability: Applicability, expected: &str) {
        let diagnostics = rule_diagnostics(source);
        let diagnostic = diagnostics
            .get(index)
            .unwrap_or_else(|| panic!("no diagnostic {index} in {diagnostics:?}"));
        let fix = diagnostic
            .fix
            .as_ref()
            .unwrap_or_else(|| panic!("a fix is expected on {diagnostic:?} in:\n{source}"));
        assert_eq!(fix.applicability(), applicability);
        let fixed = apply_fix(source, diagnostic);
        assert_eq!(fixed, expected);
        assert_parses(&fixed);
    }

    /// The chain is the only diagnostic of `source`; checks its fix.
    fn assert_rewrite(source: &str, applicability: Applicability, expected: &str) {
        assert_eq!(rule_diagnostics(source).len(), 1);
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
        assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
        assert_eq!(diagnostics[0].fix, None, "no fix for:\n{source}");
    }

    const GUIDE_BEFORE: &str = "\
if status == 200:
    handle_ok()
elif status == 404 or status == 410:
    handle_missing()
elif status in (500, 502, 503):
    retry()
else:
    fail(status)
";

    const GUIDE_AFTER: &str = "\
match status:
    case 200:
        handle_ok()
    case 404 | 410:
        handle_missing()
    case 500 | 502 | 503:
        retry()
    case _:
        fail(status)
";

    #[test]
    fn the_guide_example_at_column_zero_becomes_the_guide_match() {
        assert_safe_rewrite(GUIDE_BEFORE, GUIDE_AFTER);
    }

    #[test]
    fn the_guide_example_fix_is_one_edit_over_the_whole_if_statement() {
        let diagnostics = rule_diagnostics(GUIDE_BEFORE);
        let fix = diagnostics[0].fix.as_ref().expect("a fix is expected");
        assert_eq!(fix.applicability(), Applicability::Safe);
        assert_eq!(fix.message(), Some("Convert to `match`"));
        let [edit] = fix.edits() else {
            panic!("one edit is expected, got {:?}", fix.edits());
        };
        let statement_end = GUIDE_BEFORE.trim_end().len();
        assert_eq!(offsets(edit), (0, statement_end));
        assert_eq!(edit.content, GUIDE_AFTER.trim_end());
    }

    #[test]
    fn an_or_and_an_in_become_alternatives_joined_by_a_bar() {
        let source = text(
            r#"
if x == 1 or x == 2:
    a()
elif x in (3, 4):
    b()
elif x in [5, 6] or x == 7:
    c()
elif x in (8,):
    d()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1 | 2:
        a()
    case 3 | 4:
        b()
    case 5 | 6 | 7:
        c()
    case 8:
        d()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_set_membership_is_rewritten_with_one_alternative_per_item_but_only_displayed() {
        let source = text(
            r#"
if x == 1 or x == 2:
    a()
elif x in {3, 4}:
    b()
elif x in [5, 6] or x == 7:
    c()
elif x in {8}:
    d()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1 | 2:
        a()
    case 3 | 4:
        b()
    case 5 | 6 | 7:
        c()
    case 8:
        d()
"#,
        );
        assert_display_only_rewrite(&source, &expected);
    }

    #[test]
    fn a_flipped_float_is_rewritten_to_the_same_case_but_only_displayed() {
        let source = text(
            r#"
if x == 1:
    a()
elif Color.RED == x:
    b()
elif -2.5 == x:
    c()
elif 1j == x:
    d()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1:
        a()
    case Color.RED:
        b()
    case -2.5:
        c()
    case 1j:
        d()
"#,
        );
        assert_display_only_rewrite(&source, &expected);
    }

    #[test]
    fn a_dotted_name_becomes_a_value_pattern() {
        let source = text(
            r#"
if x == Color.RED:
    a()
elif x == Color.GREEN:
    b()
else:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case Color.RED:
        a()
    case Color.GREEN:
        b()
    case _:
        c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn is_none_becomes_case_none() {
        let source = text(
            r#"
if x is None:
    a()
elif x == 1:
    b()
elif x == 2:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case None:
        a()
    case 1:
        b()
    case 2:
        c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn is_true_and_is_false_become_case_true_and_case_false() {
        let source = text(
            r#"
if x is True:
    a()
elif x is False:
    b()
else:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case True:
        a()
    case False:
        b()
    case _:
        c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn an_else_becomes_the_wildcard_case() {
        let source = chain(&["x == 1", "x == 2"]);
        let source = with_else(source);
        let expected = text(
            r#"
match x:
    case 1:
        pass
    case 2:
        pass
    case _:
        pass
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_chain_without_an_else_has_no_wildcard_case() {
        let source = chain(&["x == 1", "x == 2", "x == 3"]);
        let expected = text(
            r#"
match x:
    case 1:
        pass
    case 2:
        pass
    case 3:
        pass
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn patterns_are_sliced_verbatim_from_the_source() {
        let source = text(
            r#"
if x == -2.5:
    a()
elif x == b"x":
    b()
elif x == 'a':
    c()
elif 1 == x:
    d()
elif x == 0x10 or x == 1_0:
    e()
"#,
        );
        let expected = text(
            r#"
match x:
    case -2.5:
        a()
    case b"x":
        b()
    case 'a':
        c()
    case 1:
        d()
    case 0x10 | 1_0:
        e()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_chain_with_a_subject_attribute_chain_keeps_the_attribute_chain_with_an_unsafe_fix() {
        let source = text(
            r#"
if self.kind == 1:
    a()
elif self.kind == 2:
    b()
else:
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
        c()
"#,
        );
        assert_unsafe_rewrite(&source, &expected);
    }

    #[test]
    fn a_chain_in_a_function_gets_its_match_at_the_if_position_and_cases_one_unit_deeper() {
        let source = text(
            r#"
def f(x):
    if x == 1:
        a()
    elif x == 2:
        b()
    else:
        c()
"#,
        );
        let expected = text(
            r#"
def f(x):
    match x:
        case 1:
            a()
        case 2:
            b()
        case _:
            c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_chain_in_a_for_in_a_function_is_indented_from_its_own_position() {
        let source = text(
            r#"
def f(items):
    for x in items:
        if x == 1:
            a()
        elif x == 2:
            b()
        else:
            c()
    return items
"#,
        );
        let expected = text(
            r#"
def f(items):
    for x in items:
        match x:
            case 1:
                a()
            case 2:
                b()
            case _:
                c()
    return items
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_two_space_file_gets_two_space_steps() {
        let source = text(
            r#"
def f(x):
  if x == 1:
    a()
  elif x == 2:
    b()
  else:
    c()
"#,
        );
        let expected = text(
            r#"
def f(x):
  match x:
    case 1:
      a()
    case 2:
      b()
    case _:
      c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_tab_indented_chain_gets_tabs() {
        let source = text(
            r#"
def f(x):
    for y in x:
        if y == 1:
            a()
        elif y == 2:
            b()
        else:
            c()
"#,
        )
        .replace("    ", "\t");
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
                c()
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
    fn an_arm_with_a_different_body_indentation_still_moves_one_unit_deeper() {
        let source = text(
            r#"
if x == 1:
    a()
elif x == 2:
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
    case 2:
      b()
    case _:
            c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_crlf_file_gets_crlf_line_endings_only() {
        let source = GUIDE_BEFORE.replace('\n', "\r\n");
        let expected = GUIDE_AFTER.replace('\n', "\r\n");
        let diagnostics = rule_diagnostics(&source);
        let [diagnostic] = &diagnostics[..] else {
            panic!("one diagnostic is expected, got {diagnostics:?}");
        };
        let fix = diagnostic.fix.as_ref().expect("a fix is expected");
        let content = &fix.edits()[0].content;
        assert_eq!(
            content.matches('\n').count(),
            content.matches("\r\n").count(),
            "a bare line feed in {content:?}"
        );
        assert!(content.contains("\r\n"));
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_crlf_chain_with_blank_lines_and_comments_keeps_crlf_only() {
        let source = text(
            r#"
def f(x):
    if x == 1:  # one
        a()

        # more
        b()
    elif x == 2:
        c()
    else:
        d()
    return x
"#,
        )
        .replace('\n', "\r\n");
        let diagnostics = rule_diagnostics(&source);
        let fixed = apply_fix(&source, &diagnostics[0]);
        assert_eq!(
            fixed.matches('\n').count(),
            fixed.matches("\r\n").count(),
            "a bare line feed in {fixed:?}"
        );
        assert_parses(&fixed);
    }

    #[test]
    fn a_comment_after_a_header_colon_stays_after_the_case() {
        let source = text(
            r#"
if x == 1:  # one
    a()
elif x == 2:  # two
    b()
else:  # other
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1:  # one
        a()
    case 2:  # two
        b()
    case _:  # other
        c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn comments_in_bodies_and_between_arms_are_kept() {
        let source = text(
            r#"
if x == 1:
    # about a
    a()  # after a
    # about b
    b()
# between the arms
elif x == 2:
    c()
# before the else
else:
    d()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1:
        # about a
        a()  # after a
        # about b
        b()
    # between the arms
    case 2:
        c()
    # before the else
    case _:
        d()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_trailing_comment_after_the_last_statement_is_outside_the_edit() {
        let source = text(
            r#"
def f(x):
    if x == 1:
        a()
    elif x == 2:
        b()
    else:
        c()  # the last statement
    # after the chain
    after()
"#,
        );
        let expected = text(
            r#"
def f(x):
    match x:
        case 1:
            a()
        case 2:
            b()
        case _:
            c()  # the last statement
    # after the chain
    after()
"#,
        );
        assert_safe_rewrite(&source, &expected);
        let diagnostics = rule_diagnostics(&source);
        let edit = &diagnostics[0].fix.as_ref().expect("a fix").edits()[0];
        let last_statement_end = source.find("c()").expect("the last statement") + "c()".len();
        assert_eq!(offsets(edit).1, last_statement_end);
    }

    #[test]
    fn code_on_the_line_after_the_chain_is_untouched() {
        let source = text(
            r#"
before()
if x == 1:
    a()
elif x == 2:
    b()
else:
    c()
after()
"#,
        );
        let expected = text(
            r#"
before()
match x:
    case 1:
        a()
    case 2:
        b()
    case _:
        c()
after()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn blank_lines_in_bodies_get_no_trailing_whitespace() {
        let source = text(
            r#"
if x == 1:
    a()

    b()

elif x == 2:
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

        b()

    case 2:
        c()
    case _:
        d()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_whitespace_only_line_in_a_body_is_kept_as_it_is() {
        let source = "if x == 1:\n    a()\n  \n    b()\nelif x == 2:\n    c()\nelse:\n    d()\n";
        let expected = "match x:\n    case 1:\n        a()\n  \n        b()\n    case 2:\n        c()\n    case _:\n        d()\n";
        assert_safe_rewrite(source, expected);
    }

    #[test]
    fn a_multi_line_body_keeps_its_relative_indentation() {
        let source = text(
            r#"
def f(x):
    if x == 1:
        total = 0
        for index in range(3):
            total += index
            if index:
                total -= 1
        return total
    elif x == 2:
        return 2
    else:
        return 3
"#,
        );
        let expected = text(
            r#"
def f(x):
    match x:
        case 1:
            total = 0
            for index in range(3):
                total += index
                if index:
                    total -= 1
            return total
        case 2:
            return 2
        case _:
            return 3
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_chain_nested_in_an_arm_is_moved_verbatim_by_the_outer_fix() {
        let source = text(
            r#"
if x == 1:
    if y == "a":
        a()
    elif y == "b":
        b()
    else:
        c()
elif x == 2:
    d()
else:
    e()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1:
        if y == "a":
            a()
        elif y == "b":
            b()
        else:
            c()
    case 2:
        d()
    case _:
        e()
"#,
        );
        assert_eq!(rule_diagnostics(&source).len(), 2);
        assert_rewrite_at(&source, 0, Applicability::Safe, &expected);
    }

    #[test]
    fn a_triple_quoted_string_on_one_line_does_not_block_the_fix() {
        let source = text(
            r#"
if x == 1:
    a("""one""")
elif x == 2:
    b()
else:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1:
        a("""one""")
    case 2:
        b()
    case _:
        c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_backslash_at_the_end_of_a_comment_in_a_body_is_not_a_continuation() {
        let source = text(
            r#"
if x == 1:
    # ends with a backslash \
    a()
elif x == 2:
    b()
else:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1:
        # ends with a backslash \
        a()
    case 2:
        b()
    case _:
        c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn comparing_with_none_true_and_false_gets_a_display_only_rewrite() {
        let source = text(
            r#"
if x == None:
    a()
elif x == True:
    b()
elif x == False:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case None:
        a()
    case True:
        b()
    case False:
        c()
"#,
        );
        assert_display_only_rewrite(&source, &expected);
    }

    #[test]
    fn a_singleton_inside_an_in_collection_gets_a_display_only_rewrite() {
        let source = text(
            r#"
if x in (1, None):
    a()
elif x == 2:
    b()
else:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1 | None:
        a()
    case 2:
        b()
    case _:
        c()
"#,
        );
        assert_display_only_rewrite(&source, &expected);
    }

    #[test]
    fn a_duplicate_literal_gets_a_display_only_rewrite() {
        let source = text(
            r#"
if x == 1:
    a()
elif x == 2:
    b()
elif x == 1:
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
    case 1:
        c()
"#,
        );
        assert_display_only_rewrite(&source, &expected);
    }

    #[test]
    fn a_body_on_its_header_line_gets_a_display_only_rewrite() {
        let source = text(
            r#"
if x == 1: a()
elif x == 2: b()
else: c()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1: a()
    case 2: b()
    case _: c()
"#,
        );
        assert_display_only_rewrite(&source, &expected);
    }

    #[test]
    fn one_arm_with_its_body_on_the_header_line_makes_the_rewrite_display_only() {
        let source = text(
            r#"
if x == 1:
    a()
elif x == 2: b()
else:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case 1:
        a()
    case 2: b()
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
if x == 1:
    total = 1 + \
        2
elif x == 2:
    b()
else:
    c()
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
        c()
"#,
        );
        assert_display_only_rewrite(&source, &expected);
    }

    #[test]
    fn a_comment_between_a_keyword_and_its_colon_gets_no_fix() {
        let source = text(
            r#"
if x == 1:
    a()
elif (  # why two
    x == 2
):
    b()
else:
    c()
"#,
        );
        assert_reported_without_a_fix(&source);
    }

    #[test]
    fn a_comment_in_the_first_header_gets_no_fix() {
        let source = text(
            r#"
if (x == 1  # one
        or x == 2):
    a()
elif x == 3:
    b()
elif x == 4:
    c()
"#,
        );
        assert_reported_without_a_fix(&source);
    }

    #[test]
    fn a_multi_line_string_in_a_body_gets_no_fix() {
        let source = text(
            r#"
if x == 1:
    text = """first
    second"""
elif x == 2:
    b()
else:
    c()
"#,
        );
        assert_reported_without_a_fix(&source);
    }

    #[test]
    fn a_multi_line_string_in_the_last_body_gets_no_fix() {
        let source = text(
            r#"
if x == 1:
    a()
elif x == 2:
    b()
else:
    text = '''
    last
    '''
"#,
        );
        assert_reported_without_a_fix(&source);
    }

    #[test]
    fn a_multi_line_bytes_or_f_string_in_a_body_gets_no_fix() {
        for literal in ["b'''a\nb'''", "f'''a\n{x}'''"] {
            let source = format!(
                "if x == 1:\n    value = {literal}\nelif x == 2:\n    b()\nelse:\n    c()\n"
            );
            assert_reported_without_a_fix(&source);
        }
    }

    #[test]
    fn a_docstring_of_a_def_in_a_body_gets_no_fix() {
        let source = text(
            r#"
if x == 1:
    def f():
        """Docs
        over two lines."""
        return 1
elif x == 2:
    b()
else:
    c()
"#,
        );
        assert_reported_without_a_fix(&source);
    }

    #[test]
    fn a_comment_in_a_header_of_a_display_only_chain_gets_no_fix() {
        let source = text(
            r#"
if x == None:
    a()
elif (  # why two
    x == 2
):
    b()
else:
    c()
"#,
        );
        assert_reported_without_a_fix(&source);
    }

    // Parenthesised dotted values: the pattern is the canonical dotted text

    #[test]
    fn a_parenthesised_name_with_an_attribute_becomes_a_dotted_pattern() {
        let source = text(
            r#"
if x == (C).A:
    a()
elif x == C.B:
    b()
else:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case C.A:
        a()
    case C.B:
        b()
    case _:
        c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_parenthesised_dotted_name_with_an_attribute_becomes_one_dotted_pattern() {
        let source = text(
            r#"
if x == (C.D).E:
    a()
elif x == C.D.F:
    b()
else:
    c()
"#,
        );
        let expected = text(
            r#"
match x:
    case C.D.E:
        a()
    case C.D.F:
        b()
    case _:
        c()
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    // Form feeds: a form feed in the indentation of a body line gets no fix at all

    const FORM_FEED_CHAIN: &str = "\
def f(x, y, log):
    if x == 1:
        if y:
            log.append('a')
\x0c            log.append('b')
        log.append('c')
    elif x == 2:
        log.append(2)
    else:
        log.append(3)
";

    #[test]
    fn a_form_feed_in_the_indentation_of_a_body_line_gives_no_fix() {
        assert_reported_without_a_fix(FORM_FEED_CHAIN);
    }

    #[test]
    fn a_form_feed_in_a_body_line_of_a_top_level_chain_gives_no_fix() {
        let source = "\
if x == 1:
    a()
\x0c    b()
elif x == 2:
    c()
else:
    d()
";
        assert_reported_without_a_fix(source);
    }

    #[test]
    fn a_form_feed_in_a_later_arm_gives_no_fix() {
        let source = "\
if x == 1:
    a()
elif x == 2:
    b()
\x0c    c()
else:
    d()
";
        assert_reported_without_a_fix(source);
    }

    #[test]
    fn a_chain_without_a_form_feed_next_to_one_with_a_form_feed_is_still_fixed() {
        let plain = text(
            r#"
def g(x):
    if x == 1:
        return 1
    elif x == 2:
        return 2
    else:
        return 3
"#,
        );
        let source = format!("{FORM_FEED_CHAIN}\n\n{plain}");
        let expected_plain = text(
            r#"
def g(x):
    match x:
        case 1:
            return 1
        case 2:
            return 2
        case _:
            return 3
"#,
        );
        let diagnostics = rule_diagnostics(&source);
        assert_eq!(diagnostics.len(), 2, "got {diagnostics:?}");
        assert_eq!(diagnostics[0].fix, None);
        let expected = format!("{FORM_FEED_CHAIN}\n\n{expected_plain}");
        assert_rewrite_at(&source, 1, Applicability::Safe, &expected);
    }

    // Tabs and spaces mixed: the unit goes in after the indentation of the `if`

    /// A test source with `»` standing for a tab.
    fn tabs(raw: &str) -> String {
        text(raw).replace('»', "\t")
    }

    #[test]
    fn a_chain_indented_by_a_tab_with_bodies_by_a_tab_and_spaces_keeps_the_tab_first() {
        let source = tabs(
            r#"
def f(x):
»if x == 1:
»    return 1
»elif x == 2:
»    return 2
»else:
»    return 3

def g(x):
»if x == 1:
»    return 1
»elif x == 2:
»    return 2
»else:
»    return 3
"#,
        );
        let expected = tabs(
            r#"
def f(x):
»match x:
»    case 1:
»        return 1
»    case 2:
»        return 2
»    case _:
»        return 3

def g(x):
»if x == 1:
»    return 1
»elif x == 2:
»    return 2
»else:
»    return 3
"#,
        );
        assert_rewrite_at(&source, 0, Applicability::Safe, &expected);
    }

    #[test]
    fn a_chain_indented_by_a_tab_with_nested_blocks_in_tabs_and_spaces_is_fixed_exactly() {
        let source = tabs(
            r#"
def f(x, y):
»if x == 1:
»    if y:
»        return 1
»    return 2
»elif x == 2:
»    return 3
»else:
»    return 4
"#,
        );
        let expected = tabs(
            r#"
def f(x, y):
»match x:
»    case 1:
»        if y:
»            return 1
»        return 2
»    case 2:
»        return 3
»    case _:
»        return 4
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_chain_indented_by_tabs_only_with_nested_blocks_is_fixed_exactly() {
        let source = tabs(
            r#"
def f(x, y):
»if x == 1:
»»if y:
»»»return 1
»»return 2
»elif x == 2:
»»return 3
»else:
»»return 4
"#,
        );
        let expected = tabs(
            r#"
def f(x, y):
»match x:
»»case 1:
»»»if y:
»»»»return 1
»»»return 2
»»case 2:
»»»return 3
»»case _:
»»»return 4
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_comment_at_column_zero_in_a_tab_indented_body_is_kept_and_the_fix_applies() {
        let source = tabs(
            r#"
def f(x):
»if x == 1:
# a comment at column 0
»»return 1
»elif x == 2:
»»return 2
»else:
»»return 3
"#,
        );
        let expected = tabs(
            r#"
def f(x):
»match x:
»»case 1:
»# a comment at column 0
»»»return 1
»»case 2:
»»»return 2
»»case _:
»»»return 3
"#,
        );
        assert_safe_rewrite(&source, &expected);
    }

    #[test]
    fn a_body_line_that_does_not_start_with_the_indentation_of_the_if_gives_no_fix() {
        let source = tabs(
            r#"
def f(x):
»if x == 1:
»»return [
1,
»»]
»elif x == 2:
»»return 2
»else:
»»return 3
"#,
        );
        assert_reported_without_a_fix(&source);
    }

    #[test]
    fn a_bracket_continuation_at_column_zero_in_a_space_indented_chain_gives_no_fix() {
        let source = text(
            r#"
def f(x):
    if x == 1:
        return [
1,
        ]
    elif x == 2:
        return 2
    else:
        return 3
"#,
        );
        assert_reported_without_a_fix(&source);
    }

    #[test]
    fn a_tab_after_the_indentation_of_the_if_with_a_unit_that_is_not_a_multiple_of_eight_gives_no_fix()
     {
        let source = tabs(
            r#"
if x == 1:
    if y:
    »a()
elif x == 2:
    b()
else:
    c()
"#,
        );
        assert_parses(&source);
        assert_reported_without_a_fix(&source);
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

    #[test]
    fn the_fixture_diagnostics_match_the_snapshot() {
        let diagnostics = lint(FIXTURE);
        assert_snapshot!(render(FIXTURE, &diagnostics));
    }

    #[test]
    fn the_fixture_has_no_syntax_errors_and_only_knr001_diagnostics() {
        let diagnostics = lint(FIXTURE);
        assert!(!diagnostics.is_empty());
        assert!(
            diagnostics
                .iter()
                .all(|d| d.kind == DiagnosticKind::Rule(Rule::IfChainToMatch.code())),
            "got {diagnostics:?}"
        );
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
    fn the_fixture_has_expected_and_unreported_cases() {
        let expect = FIXTURE
            .lines()
            .filter(|line| line.trim() == "# expect: KNR001")
            .count();
        let ok = FIXTURE
            .lines()
            .filter(|line| line.trim().starts_with("# ok:"))
            .count();
        assert!(expect >= 30, "{expect} reported cases");
        assert!(ok >= 30, "{ok} unreported cases");
    }

    #[test]
    fn the_fixture_holds_the_guide_example_verbatim_once() {
        let example = "\
    if status == 200:
        handle_ok()
    elif status == 404 or status == 410:
        handle_missing()
    elif status in (500, 502, 503):
        retry()
    else:
        fail(status)
";
        assert_eq!(FIXTURE.matches(example).count(), 1);
    }

    #[test]
    fn the_fixture_holds_safe_unsafe_display_only_and_no_fix_diagnostics() {
        let diagnostics = lint(FIXTURE);
        let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert!(messages.contains(&BASE_MESSAGE));
        assert!(
            messages
                .iter()
                .any(|message| message.ends_with("is compared more than once")),
            "the fixture holds a duplicate case"
        );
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
        for diagnostic in &diagnostics {
            let is_unsafe = diagnostic
                .fix
                .as_ref()
                .is_some_and(|fix| fix.applicability() == Applicability::Unsafe);
            if is_unsafe {
                let subject = diagnostic
                    .message
                    .split_once("chain on `")
                    .and_then(|(_, rest)| rest.split_once('`'))
                    .map_or("", |(subject, _)| subject);
                assert!(
                    subject.contains('.'),
                    "an unsafe fix of the fixture is on an attribute subject, got {diagnostic:?}"
                );
            }
        }
    }

    // The guards over the fixture: the fixed output re-parses, a second fix changes nothing, and
    // the fix keeps what it must keep

    fn fix(source: &str) -> FixResult {
        fix_source(
            Path::new("KNR001.py"),
            source,
            &LinterSettings::default(),
            false,
        )
    }

    fn top_level_def_names(source: &str) -> Vec<&str> {
        source
            .lines()
            .filter_map(|line| line.strip_prefix("def "))
            .filter_map(|rest| rest.split('(').next())
            .collect()
    }

    #[test]
    fn the_fixture_parses() {
        assert!(parse_module(FIXTURE).is_ok());
    }

    #[test]
    fn the_fixed_fixture_parses() {
        let result = fix(FIXTURE);

        assert_eq!(result.introduced_syntax_error, None);
        if let Err(error) = parse_module(&result.source) {
            panic!("the fixed fixture does not parse: {error}");
        }
    }

    #[test]
    fn fixing_the_fixed_fixture_changes_nothing() {
        let first = fix(FIXTURE);
        assert!(first.fixed > 0);

        let second = fix(&first.source);

        assert_eq!(second.fixed, 0);
        assert_eq!(second.source, first.source);
        assert_eq!(second.introduced_syntax_error, None);
    }

    #[test]
    fn the_fixed_fixture_contains_the_example_of_the_guide_indented_once() {
        let result = fix(FIXTURE);
        let indented: String = GUIDE_AFTER
            .lines()
            .map(|line| format!("    {line}\n"))
            .collect();

        assert!(result.fixed > 0);
        assert!(
            result.source.contains(&indented),
            "the guide's `match` is missing from the fixed fixture"
        );
    }

    #[test]
    fn every_top_level_function_is_still_there_in_the_same_order() {
        let result = fix(FIXTURE);

        let before = top_level_def_names(FIXTURE);
        assert!(!before.is_empty());
        assert_eq!(top_level_def_names(&result.source), before);
    }

    #[test]
    fn no_diagnostic_of_the_fixed_fixture_has_a_safe_fix() {
        let result = fix(FIXTURE);

        let safe: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic
                    .fix
                    .iter()
                    .any(|fix| fix.applicability() == Applicability::Safe)
            })
            .collect();
        assert!(safe.is_empty(), "safe fixes left: {safe:?}");
    }

    #[test]
    fn the_fixed_fixture_matches_its_snapshot() {
        let result = fix(FIXTURE);

        insta::assert_snapshot!("knr001_fixture_fixed", result.source);
    }

    #[test]
    fn a_fixture_with_crlf_line_endings_is_fixed_to_crlf_only() {
        let crlf = FIXTURE.replace('\n', "\r\n");

        let result = fix(&crlf);

        assert!(result.fixed > 0);
        assert_eq!(result.introduced_syntax_error, None);
        assert!(
            !result.source.replace("\r\n", "").contains('\n'),
            "a bare line feed is left in the fixed output"
        );
        assert!(result.source.contains("match status:\r\n"));
        if let Err(error) = parse_module(&result.source) {
            panic!("the fixed CRLF fixture does not parse: {error}");
        }
    }

    // The minimum of branches (`min-branches`): this rule reads its own option

    fn knr001_with_min_branches(min_branches: usize) -> LinterSettings {
        LinterSettings {
            rule_options: RuleOptions {
                if_chain_to_match: ChainOptions { min_branches },
                ..RuleOptions::default()
            },
            ..LinterSettings::default()
        }
    }

    fn knr002_with_min_branches(min_branches: usize) -> LinterSettings {
        LinterSettings {
            rule_options: RuleOptions {
                isinstance_chain_to_match: ChainOptions { min_branches },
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

    const TWO_ARMS_ELIF: &str = "if status == 1:\n    one()\nelif status == 2:\n    two()\n";

    const TWO_ARMS_ELSE: &str = "if status == 1:\n    one()\nelse:\n    other()\n";

    #[test]
    fn a_two_arm_chain_is_not_reported_by_default() {
        for source in [TWO_ARMS_ELIF, TWO_ARMS_ELSE] {
            let diagnostics = lint(source);
            assert!(diagnostics.is_empty(), "got {diagnostics:?} for:\n{source}");
        }
    }

    #[test]
    fn a_two_arm_chain_is_reported_when_min_branches_is_two() {
        let settings = knr001_with_min_branches(2);
        for source in [TWO_ARMS_ELIF, TWO_ARMS_ELSE] {
            let diagnostics = lint_with(source, &settings);
            assert_eq!(diagnostics.len(), 1, "got {diagnostics:?} for:\n{source}");
            assert_eq!(
                diagnostics[0].kind,
                DiagnosticKind::Rule(Rule::IfChainToMatch.code())
            );
            assert_eq!(diagnostics[0].message, BASE_MESSAGE);
            assert_eq!(usize::from(diagnostics[0].range.start()), 0);
        }
    }

    #[test]
    fn a_single_arm_is_not_reported_even_when_min_branches_is_two() {
        let settings = knr001_with_min_branches(2);
        let diagnostics = lint_with("if status == 1:\n    one()\n", &settings);
        assert!(diagnostics.is_empty(), "got {diagnostics:?}");
    }

    #[test]
    fn a_three_arm_chain_is_still_reported_when_min_branches_is_two() {
        let source = chain(&["status == 1", "status == 2", "status == 3"]);
        assert_eq!(lint_with(&source, &knr001_with_min_branches(2)).len(), 1);
    }

    #[test]
    fn min_branches_four_silences_a_three_arm_chain() {
        let settings = knr001_with_min_branches(4);
        let three = chain(&["status == 1", "status == 2", "status == 3"]);
        assert_eq!(lint(&three).len(), 1, "the default reports it");
        assert!(lint_with(&three, &settings).is_empty());
        assert!(
            lint_with(
                &with_else(chain(&["status == 1", "status == 2"])),
                &settings
            )
            .is_empty()
        );
    }

    #[test]
    fn min_branches_four_reports_a_four_arm_chain() {
        let settings = knr001_with_min_branches(4);
        let four = chain(&["status == 1", "status == 2", "status == 3", "status == 4"]);
        assert_eq!(lint_with(&four, &settings).len(), 1);
        let four_with_else = with_else(chain(&["status == 1", "status == 2", "status == 3"]));
        assert_eq!(lint_with(&four_with_else, &settings).len(), 1);
    }

    #[test]
    fn the_isinstance_rule_option_does_not_make_this_rule_report_a_two_arm_chain() {
        let settings = knr002_with_min_branches(2);
        for source in [TWO_ARMS_ELIF, TWO_ARMS_ELSE] {
            let diagnostics = lint_with(source, &settings);
            assert!(diagnostics.is_empty(), "got {diagnostics:?} for:\n{source}");
        }
    }

    #[test]
    fn the_isinstance_rule_option_does_not_silence_this_rule() {
        let three = chain(&["status == 1", "status == 2", "status == 3"]);
        assert_eq!(lint_with(&three, &knr002_with_min_branches(4)).len(), 1);
    }

    #[test]
    fn this_rules_option_does_not_apply_to_the_other_rule() {
        let source = format!(
            "{TWO_ARMS_ELIF}if isinstance(x, int):\n    pass\nelif isinstance(x, str):\n    pass\n"
        );
        let diagnostics = lint_with(&source, &knr001_with_min_branches(2));
        assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
        assert_eq!(
            diagnostics[0].kind,
            DiagnosticKind::Rule(Rule::IfChainToMatch.code())
        );
    }

    #[test]
    fn a_two_arm_chain_with_an_elif_becomes_a_match_on_python_3_10() {
        let settings = knr001_with_min_branches(2);
        let result = fix_with_settings(TWO_ARMS_ELIF, &settings);
        assert_eq!(result.fixed, 1);
        assert_eq!(result.introduced_syntax_error, None);
        assert_eq!(
            result.source,
            "match status:\n    case 1:\n        one()\n    case 2:\n        two()\n"
        );
        assert!(parse_module(&result.source).is_ok());
        let again = fix_with_settings(&result.source, &settings);
        assert_eq!(again.fixed, 0);
        assert_eq!(again.source, result.source);
    }

    #[test]
    fn a_two_arm_chain_with_an_else_becomes_a_match_with_a_wildcard_on_python_3_10() {
        let settings = knr001_with_min_branches(2);
        let result = fix_with_settings(TWO_ARMS_ELSE, &settings);
        assert_eq!(result.fixed, 1);
        assert_eq!(result.introduced_syntax_error, None);
        assert_eq!(
            result.source,
            "match status:\n    case 1:\n        one()\n    case _:\n        other()\n"
        );
        assert!(parse_module(&result.source).is_ok());
        let again = fix_with_settings(&result.source, &settings);
        assert_eq!(again.fixed, 0);
        assert_eq!(again.source, result.source);
    }

    #[test]
    fn a_two_arm_chain_is_a_dict_dispatch_on_python_3_8_and_3_9() {
        for version in [PythonVersion::PY38, PythonVersion::PY39] {
            let settings = LinterSettings {
                target_version: version,
                ..knr001_with_min_branches(2)
            };
            let result = fix_with_settings(TWO_ARMS_ELIF, &settings);
            assert_eq!(result.fixed, 1, "{version:?}");
            assert_eq!(
                result.source,
                "{\n    2: lambda: two(),\n    1: lambda: one(),\n}.get(status, lambda: None)()\n",
                "{version:?}"
            );
            assert!(parse_module(&result.source).is_ok(), "{version:?}");

            let result = fix_with_settings(TWO_ARMS_ELSE, &settings);
            assert_eq!(result.fixed, 1, "{version:?}");
            assert_eq!(
                result.source, "{\n    1: lambda: one(),\n}.get(status, lambda: other())()\n",
                "{version:?}"
            );
            assert!(parse_module(&result.source).is_ok(), "{version:?}");
        }
    }

    #[test]
    fn a_two_arm_chain_is_left_alone_by_the_fix_with_the_default_minimum() {
        for source in [TWO_ARMS_ELIF, TWO_ARMS_ELSE] {
            let result = fix_with_settings(source, &LinterSettings::default());
            assert_eq!(result.fixed, 0);
            assert_eq!(result.source, source);
        }
    }
}
