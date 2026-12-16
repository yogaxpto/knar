//! The checker: walks the AST once and calls each enabled rule's hooks.

use knar_diagnostics::Diagnostic;
use knar_python::ast::visitor::{self, Visitor};
use knar_python::ast::{Expr, ModModule, PythonVersion, Stmt};
use knar_python::trivia::CommentRanges;

use crate::registry::Rule;
use crate::rules::if_chain_to_match;
use crate::rules::isinstance_chain::{self, ModuleBindings};
use crate::settings::{DEFAULT_TARGET_VERSION, RuleOptions};

/// What a walk found and how much it walked.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    pub diagnostics: Vec<Diagnostic>,
    pub statements_visited: usize,
    pub expressions_visited: usize,
}

/// Walks one module and collects what the enabled rules report.
pub struct Checker<'a> {
    source: &'a str,
    comment_ranges: &'a CommentRanges,
    rules: &'a [Rule],
    /// The names the module binds, computed once when a rule that needs them is enabled.
    module_bindings: Option<ModuleBindings>,
    /// The oldest Python version the code must run on.
    target_version: PythonVersion,
    /// The options of the rules.
    rule_options: RuleOptions,
    /// Whether the nearest enclosing scope of the statement being visited is a class body.
    in_class_body: bool,
    outcome: CheckOutcome,
}

impl<'a> Checker<'a> {
    pub fn new(source: &'a str, comment_ranges: &'a CommentRanges, rules: &'a [Rule]) -> Self {
        Self {
            source,
            comment_ranges,
            rules,
            module_bindings: None,
            target_version: DEFAULT_TARGET_VERSION,
            rule_options: RuleOptions::default(),
            in_class_body: false,
            outcome: CheckOutcome::default(),
        }
    }

    /// Sets the oldest Python version the code must run on; rules that pick their rewrite by
    /// version read it back with [`Checker::target_version`].
    #[must_use]
    pub fn with_target_version(mut self, target_version: PythonVersion) -> Self {
        self.target_version = target_version;
        self
    }

    /// Sets the options the rules read with [`Checker::rule_options`].
    #[must_use]
    pub fn with_rule_options(mut self, rule_options: RuleOptions) -> Self {
        self.rule_options = rule_options;
        self
    }

    /// The options of the rules.
    pub(crate) fn rule_options(&self) -> &RuleOptions {
        &self.rule_options
    }

    /// The oldest Python version the code must run on.
    pub(crate) fn target_version(&self) -> PythonVersion {
        self.target_version
    }

    /// Whether the nearest enclosing scope of the statement being checked is a class body: a
    /// `def` or `lambda` inside the class starts a scope of its own.
    pub(crate) fn in_class_body(&self) -> bool {
        self.in_class_body
    }

    /// The source text being checked.
    pub(crate) fn source(&self) -> &'a str {
        self.source
    }

    /// The comments of the source being checked.
    pub(crate) fn comment_ranges(&self) -> &'a CommentRanges {
        self.comment_ranges
    }

    /// The names the module binds, when an enabled rule asked for them.
    pub(crate) fn module_bindings(&self) -> Option<&ModuleBindings> {
        self.module_bindings.as_ref()
    }

    /// Records a diagnostic found by a rule.
    pub(crate) fn report(&mut self, diagnostic: Diagnostic) {
        self.outcome.diagnostics.push(diagnostic);
    }

    /// Walks every statement and expression, calling each enabled rule's hooks.
    pub fn check_module(mut self, module: &ModModule) -> CheckOutcome {
        if self
            .rules
            .iter()
            .any(|rule| matches!(rule, Rule::IfChainToMatch | Rule::IsinstanceChainToMatch))
        {
            self.module_bindings = Some(ModuleBindings::of(module));
        }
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

    // One arm per rule; a rule with no hook of a kind has an empty arm.
    fn run_stmt_hook(&mut self, rule: Rule, stmt: &Stmt) {
        match rule {
            Rule::IfChainToMatch => {
                if let Stmt::If(stmt_if) = stmt {
                    if_chain_to_match::check_if(self, stmt_if);
                }
            }
            Rule::IsinstanceChainToMatch => {
                if let Stmt::If(stmt_if) = stmt {
                    isinstance_chain::check_if(self, stmt_if);
                }
            }
        }
    }

    fn run_expr_hook(&mut self, rule: Rule, _expr: &Expr) {
        match rule {
            Rule::IfChainToMatch | Rule::IsinstanceChainToMatch => {}
        }
    }
}

impl<'a, 'ast> Visitor<'ast> for Checker<'a> {
    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        self.outcome.statements_visited += 1;
        self.check_stmt(stmt);
        let outer_scope_is_class = self.in_class_body;
        match stmt {
            Stmt::ClassDef(_) => self.in_class_body = true,
            Stmt::FunctionDef(_) => self.in_class_body = false,
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
        self.in_class_body = outer_scope_is_class;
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
    use knar_python::trivia::CommentRanges;

    use super::*;

    fn outcome(source: &str) -> CheckOutcome {
        outcome_with(source, &[])
    }

    fn outcome_with(source: &str, rules: &[Rule]) -> CheckOutcome {
        let parsed = parse_module(source).expect("the test source is valid Python");
        let comment_ranges = CommentRanges::from(parsed.tokens());
        Checker::new(source, &comment_ranges, rules).check_module(parsed.syntax())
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

    #[test]
    fn the_checker_exposes_the_source_and_the_comment_ranges() {
        let source = "x = 1  # one\ny = 2\n";
        let parsed = parse_module(source).expect("the test source is valid Python");
        let comment_ranges = CommentRanges::from(parsed.tokens());
        let checker = Checker::new(source, &comment_ranges, &[]);
        assert_eq!(checker.source(), source);
        assert_eq!(checker.comment_ranges().len(), 1);
    }

    #[test]
    fn a_checker_without_comment_ranges_sees_none() {
        let comment_ranges = CommentRanges::default();
        let checker = Checker::new("x = 1\n", &comment_ranges, &[]);
        assert_eq!(checker.comment_ranges().len(), 0);
    }

    #[test]
    fn an_enabled_rule_reports_through_the_checker() {
        let source = "if x == 1:\n    pass\nelif x == 2:\n    pass\nelif x == 3:\n    pass\n";
        let outcome = outcome_with(source, &[Rule::IfChainToMatch]);
        assert_eq!(
            outcome.diagnostics.len(),
            1,
            "got {:?}",
            outcome.diagnostics
        );
        assert_eq!(
            outcome.diagnostics[0].kind,
            knar_diagnostics::DiagnosticKind::Rule(Rule::IfChainToMatch.code())
        );
    }

    #[test]
    fn a_disabled_rule_reports_nothing_and_counts_stay_the_same() {
        let source = "if x == 1:\n    pass\nelif x == 2:\n    pass\nelif x == 3:\n    pass\n";
        let disabled = outcome_with(source, &[]);
        let enabled = outcome_with(source, &[Rule::IfChainToMatch]);
        assert!(disabled.diagnostics.is_empty());
        assert_eq!(disabled.statements_visited, enabled.statements_visited);
        assert_eq!(disabled.expressions_visited, enabled.expressions_visited);
    }
}
