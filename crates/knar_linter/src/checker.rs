//! The checker: walks the AST once and calls each enabled rule's hooks.

use knar_diagnostics::Diagnostic;
use knar_python::ast::visitor::{self, Visitor};
use knar_python::ast::{Expr, ModModule, Stmt};

use crate::registry::Rule;

/// What a walk found and how much it walked.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    pub diagnostics: Vec<Diagnostic>,
    pub statements_visited: usize,
    pub expressions_visited: usize,
}

/// Walks one module and collects what the enabled rules report.
pub struct Checker<'a> {
    // Rules read the source for fixes and slicing; no rule exists yet in M1.
    #[expect(dead_code, reason = "first read by a rule in M2")]
    source: &'a str,
    rules: &'a [Rule],
    outcome: CheckOutcome,
}

impl<'a> Checker<'a> {
    pub fn new(source: &'a str, rules: &'a [Rule]) -> Self {
        Self {
            source,
            rules,
            outcome: CheckOutcome::default(),
        }
    }

    /// Walks every statement and expression, calling each enabled rule's hooks.
    pub fn check_module(mut self, module: &ModModule) -> CheckOutcome {
        self.visit_body(&module.body);
        self.outcome
    }

    /// Runs the statement hooks of every enabled rule.
    fn check_stmt(&mut self, stmt: &Stmt) {
        let rules = self.rules;
        for &rule in rules {
            self.run_stmt_hook(rule, stmt);
        }
    }

    /// Runs the expression hooks of every enabled rule.
    fn check_expr(&mut self, expr: &Expr) {
        let rules = self.rules;
        for &rule in rules {
            self.run_expr_hook(rule, expr);
        }
    }

    // `Rule` has no variants yet, so these matches are empty; M2 adds one arm per rule.
    fn run_stmt_hook(&mut self, rule: Rule, _stmt: &Stmt) {
        match rule {}
    }

    fn run_expr_hook(&mut self, rule: Rule, _expr: &Expr) {
        match rule {}
    }
}

impl<'a, 'ast> Visitor<'ast> for Checker<'a> {
    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        self.outcome.statements_visited += 1;
        self.check_stmt(stmt);
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        self.outcome.expressions_visited += 1;
        self.check_expr(expr);
        visitor::walk_expr(self, expr);
    }
}

#[cfg(test)]
mod tests {
    use knar_python::parser::parse_module;

    use super::*;

    fn outcome(source: &str) -> CheckOutcome {
        let parsed = parse_module(source).expect("the test source is valid Python");
        Checker::new(source, &[]).check_module(parsed.syntax())
    }

    fn counts(source: &str) -> (usize, usize) {
        let outcome = outcome(source);
        (outcome.statements_visited, outcome.expressions_visited)
    }

    #[test]
    fn empty_module_visits_nothing() {
        let outcome = outcome("");
        assert_eq!(outcome, CheckOutcome::default());
        assert_eq!(outcome.statements_visited, 0);
        assert_eq!(outcome.expressions_visited, 0);
    }

    #[test]
    fn counts_nested_statements_and_expressions() {
        // Statements: `x = 1`, `if`, `y = f(x, 2)`.
        // Expressions: `x`, `1`; `x`; `y`, `f(x, 2)`, `f`, `x`, `2`.
        let source = "x = 1\nif x:\n    y = f(x, 2)\n";
        assert_eq!(counts(source), (3, 8));
    }

    #[test]
    fn counts_a_statement_without_expressions() {
        assert_eq!(counts("pass\n"), (1, 0));
    }

    #[test]
    fn counts_the_body_of_a_function() {
        // Statements: `def`, `return`. Expressions: `a + 1`, `a`, `1`.
        let source = "def f(a):\n    return a + 1\n";
        assert_eq!(counts(source), (2, 3));
    }

    #[test]
    fn counts_a_loop_and_its_body() {
        // Statements: `for`, `pass`. Expressions: `i`, `x`.
        let source = "for i in x:\n    pass\n";
        assert_eq!(counts(source), (2, 2));
    }

    #[test]
    fn no_rules_means_no_diagnostics() {
        let outcome = outcome("x = 1\nif x:\n    y = f(x, 2)\n");
        assert!(outcome.diagnostics.is_empty());
    }
}
