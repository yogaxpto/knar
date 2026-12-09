//! A syntactic census of the names a module binds, the evidence KNR002 weighs its fixes with.
//!
//! The census walks every scope of the module (functions, lambdas, classes and comprehensions
//! included) and counts, per name, the statements and targets that bind it. It does not resolve
//! scopes: a parameter `int` of some function counts against the builtin `int` of the whole
//! module, because telling which uses it shadows needs the scope analysis this linter does not
//! have. Over-counting only makes a fix less safe, never wrongly safe.
//!
//! What binds a name: assignment, annotated and augmented assignment targets, `del` targets,
//! `for` and comprehension targets, `with ... as`, `except ... as`, `:=`, `import` and `from`
//! imports (`import a.b` binds `a`), `def`, `async def` and `class` names, parameters of
//! functions and lambdas, `global` and `nonlocal` declarations, match captures, type parameters,
//! `type` aliases, and a store or `del` on an attribute of `builtins` or `__builtins__`. A star
//! import is recorded as such, since it may bind any name. Not detected: `globals()[...]`,
//! `setattr`, `exec` and patching from another module.

use std::collections::HashMap;

use knar_python::ast::visitor::{self, Visitor};
use knar_python::ast::{
    Alias, ExceptHandler, Expr, ExprContext, ModModule, Parameter, Pattern, Stmt, StmtClassDef,
    TypeParam,
};

/// The modules whose attributes are the builtins: a store on one binds the builtin name.
const BUILTINS_MODULES: [&str; 2] = ["builtins", "__builtins__"];

/// What the module does with one name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Binding {
    /// How many times the name is bound.
    count: usize,
    /// Whether the first binding is a plain module-scope `class` statement.
    plain_module_class: bool,
}

/// The names a module binds, and whether it has a star import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ModuleBindings {
    names: HashMap<String, Binding>,
    star_import: bool,
}

impl ModuleBindings {
    /// Takes the census of `module`.
    pub(crate) fn of(module: &ModModule) -> Self {
        let mut census = Census {
            bindings: Self::default(),
            scope_depth: 0,
        };
        census.visit_body(&module.body);
        census.bindings
    }

    /// Whether `name` is bound anywhere in the module.
    pub(crate) fn is_bound(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    /// Whether `name` is bound by exactly one `class` statement that is in module scope, has no
    /// decorator and no keyword argument, and by nothing else: its definition cannot be
    /// replaced, wrapped or given a metaclass behind the chain's back.
    pub(crate) fn is_safe_class(&self, name: &str) -> bool {
        self.names
            .get(name)
            .is_some_and(|binding| binding.count == 1 && binding.plain_module_class)
    }

    /// Whether the module has a `from ... import *`, which may bind any name.
    pub(crate) fn has_star_import(&self) -> bool {
        self.star_import
    }

    /// Records one binding of `name`.
    fn bind(&mut self, name: &str) {
        self.names.entry(name.to_string()).or_default().count += 1;
    }

    /// Records a `class` statement binding `name`; `plain_module_class` tells whether it is a
    /// plain module-scope class, which only counts when it is the first binding.
    fn bind_class(&mut self, name: &str, plain_module_class: bool) {
        let binding = self.names.entry(name.to_string()).or_default();
        binding.count += 1;
        binding.plain_module_class = plain_module_class && binding.count == 1;
    }
}

/// Walks a module and records every binding in `bindings`.
struct Census {
    bindings: ModuleBindings,
    /// How many function and class bodies the walk is inside of; 0 is module scope.
    scope_depth: usize,
}

impl Census {
    /// Records a `class` statement; it is a plain module-scope class when it is outside every
    /// function and class body and has neither decorators nor keyword arguments.
    fn bind_class(&mut self, class: &StmtClassDef) {
        let has_keywords = class
            .arguments
            .as_ref()
            .is_some_and(|arguments| !arguments.keywords.is_empty());
        let plain = self.scope_depth == 0 && class.decorator_list.is_empty() && !has_keywords;
        self.bindings.bind_class(class.name.as_str(), plain);
    }

    /// Records the name a `from ... import` alias binds, or the star import.
    fn bind_from_import(&mut self, alias: &Alias) {
        if alias.name.as_str() == "*" {
            self.bindings.star_import = true;
            return;
        }
        let bound = alias.asname.as_ref().unwrap_or(&alias.name);
        self.bindings.bind(bound.as_str());
    }
}

impl<'a> Visitor<'a> for Census {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(function) => {
                self.bindings.bind(function.name.as_str());
                self.scope_depth += 1;
                visitor::walk_stmt(self, stmt);
                self.scope_depth -= 1;
            }
            Stmt::ClassDef(class) => {
                self.bind_class(class);
                self.scope_depth += 1;
                visitor::walk_stmt(self, stmt);
                self.scope_depth -= 1;
            }
            Stmt::Import(import) => {
                for alias in &import.names {
                    let bound = match &alias.asname {
                        Some(asname) => asname.as_str(),
                        None => alias.name.split('.').next().unwrap_or_default(),
                    };
                    self.bindings.bind(bound);
                }
            }
            Stmt::ImportFrom(import) => {
                for alias in &import.names {
                    self.bind_from_import(alias);
                }
            }
            Stmt::Global(global) => {
                for name in &global.names {
                    self.bindings.bind(name.as_str());
                }
            }
            Stmt::Nonlocal(nonlocal) => {
                for name in &nonlocal.names {
                    self.bindings.bind(name.as_str());
                }
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) if matches!(name.ctx, ExprContext::Store | ExprContext::Del) => {
                self.bindings.bind(name.id.as_str());
            }
            Expr::Attribute(attribute)
                if matches!(attribute.ctx, ExprContext::Store | ExprContext::Del)
                    && matches!(
                        &*attribute.value,
                        Expr::Name(root) if BUILTINS_MODULES.contains(&root.id.as_str())
                    ) =>
            {
                self.bindings.bind(attribute.attr.as_str());
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }

    fn visit_parameter(&mut self, parameter: &'a Parameter) {
        self.bindings.bind(parameter.name.as_str());
        visitor::walk_parameter(self, parameter);
    }

    fn visit_except_handler(&mut self, except_handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(handler) = except_handler;
        if let Some(name) = &handler.name {
            self.bindings.bind(name.as_str());
        }
        visitor::walk_except_handler(self, except_handler);
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        let captured = match pattern {
            Pattern::MatchAs(as_pattern) => as_pattern.name.as_ref(),
            Pattern::MatchStar(star) => star.name.as_ref(),
            Pattern::MatchMapping(mapping) => mapping.rest.as_ref(),
            _ => None,
        };
        if let Some(name) = captured {
            self.bindings.bind(name.as_str());
        }
        visitor::walk_pattern(self, pattern);
    }

    fn visit_type_param(&mut self, type_param: &'a TypeParam) {
        let name = match type_param {
            TypeParam::TypeVar(type_var) => &type_var.name,
            TypeParam::TypeVarTuple(type_var_tuple) => &type_var_tuple.name,
            TypeParam::ParamSpec(param_spec) => &param_spec.name,
        };
        self.bindings.bind(name.as_str());
        visitor::walk_type_param(self, type_param);
    }
}
