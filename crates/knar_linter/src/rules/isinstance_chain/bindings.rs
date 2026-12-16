//! A syntactic census of the names a module binds, the evidence KNR001 and KNR002 weigh their
//! fixes with.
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
//! functions and lambdas, `global` and `nonlocal` declarations, match captures, type parameters
//! and `type` aliases. A star import is recorded as such, since it may bind any name.
//!
//! The census also tells whether every binding of a name is an alias of a plain `import`
//! statement (`import M`, `import M.sub`, `import X as M`): see
//! [`ModuleBindings::is_only_imported`]. `global M` and `del M` count as other bindings, as does
//! any binding that is not an import alias, so none of them can hide behind an import.
//!
//! Builtins patched through the builtins module also bind. A *module reference* is the name
//! `builtins`, the name `__builtins__` or an alias; a *namespace* is the name `__builtins__`,
//! `M.__dict__`, `vars(M)` for a module reference `M`, or an alias:
//!
//! - `M.x = ...`, `M.x += ...` and `del M.x` bind `x`; a store or `del` of `M.__dict__` itself
//!   rebinds every builtin;
//! - `N[k] = ...`, `N[k] += ...` and `del N[k]` for a namespace `N`, and `setattr(M, k, v)` and
//!   `delattr(M, k)`, bind `k` when it is a string literal (implicit concatenation included),
//!   and rebind every builtin for any other key;
//! - a call of `N.update`, `N.setdefault`, `N.pop`, `N.popitem`, `N.clear`, `N.__setitem__`,
//!   `N.__delitem__`, `M.__setattr__` or `M.__delattr__` rebinds every builtin;
//! - any binding of the name `__builtins__` rebinds every builtin.
//!
//! An *alias* is a name bound by `import builtins as X`, or by `X = E`, `X: T = E` or `(X := E)`
//! with `E` a module reference or a namespace, followed to a fixed point across every scope and
//! wherever the statement sits in the file. Rebinding every builtin makes
//! [`ModuleBindings::is_bound`] true for every name.
//!
//! Not detected: aliases made by tuple unpacking, `sys.modules["builtins"]`,
//! `importlib.import_module`, `getattr` or a value passed through a function; `globals()[...]`,
//! `vars()[...]`, `exec` and `eval`; and patching from another module.

use std::collections::{HashMap, HashSet};

use knar_python::ast::visitor::{self, Visitor};
use knar_python::ast::{
    Alias, ExceptHandler, Expr, ExprCall, ExprContext, ModModule, Parameter, Pattern, Stmt,
    StmtClassDef, TypeParam,
};

/// The name of the builtins module.
const BUILTINS_MODULE: &str = "builtins";

/// The name that holds the builtins namespace of a module: a dict in an imported module.
const BUILTINS_NAMESPACE: &str = "__builtins__";

/// The methods of a dict that change it.
const MUTATING_METHODS: [&str; 7] = [
    "update",
    "setdefault",
    "pop",
    "popitem",
    "clear",
    "__setitem__",
    "__delitem__",
];

/// What the module does with one name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Binding {
    /// How many times the name is bound.
    count: usize,
    /// Whether the first binding is a plain module-scope `class` statement.
    plain_module_class: bool,
    /// How many of the bindings are an alias of a plain `import` statement.
    imports: usize,
}

/// The names a module binds, and whether it has a star import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ModuleBindings {
    names: HashMap<String, Binding>,
    star_import: bool,
    /// Whether the module may rebind any builtin, which makes every name bound.
    every_builtin_rebound: bool,
}

impl ModuleBindings {
    /// Takes the census of `module`.
    pub(crate) fn of(module: &ModModule) -> Self {
        let mut census = Census {
            bindings: Self::default(),
            aliases: Aliases::of(module),
            scope_depth: 0,
        };
        census.visit_body(&module.body);
        census.bindings
    }

    /// Whether `name` is bound anywhere in the module, or the module may rebind any builtin.
    pub(crate) fn is_bound(&self, name: &str) -> bool {
        self.every_builtin_rebound || self.names.contains_key(name)
    }

    /// Whether `name` is bound by exactly one `class` statement that is in module scope, has no
    /// decorator and no keyword argument, and by nothing else: its definition cannot be
    /// replaced, wrapped or given a metaclass behind the chain's back.
    pub(crate) fn is_safe_class(&self, name: &str) -> bool {
        self.names
            .get(name)
            .is_some_and(|binding| binding.count == 1 && binding.plain_module_class)
    }

    /// Whether `name` is bound, anywhere in the module, only by aliases of plain `import`
    /// statements (`import M`, `import M.sub`, `import X as M`, `import X.Y as M`), and the module
    /// has no star import: the name then stands for a module, whatever the scope. A name bound
    /// by anything else (an assignment, a parameter, a `from ... import`, `global`, `del`, ...),
    /// or by nothing, is not.
    pub(crate) fn is_only_imported(&self, name: &str) -> bool {
        !self.star_import
            && self
                .names
                .get(name)
                .is_some_and(|binding| binding.count == binding.imports)
    }

    /// Whether the module has a `from ... import *`, which may bind any name.
    pub(crate) fn has_star_import(&self) -> bool {
        self.star_import
    }

    /// Records that the module may rebind any builtin.
    fn rebind_every_builtin(&mut self) {
        self.every_builtin_rebound = true;
    }

    /// Records one binding of `name`; binding `__builtins__` rebinds every builtin.
    fn bind(&mut self, name: &str) -> &mut Binding {
        if name == BUILTINS_NAMESPACE {
            self.rebind_every_builtin();
        }
        let binding = self.names.entry(name.to_string()).or_default();
        binding.count += 1;
        binding
    }

    /// Records an alias of a plain `import` statement binding `name`.
    fn bind_import(&mut self, name: &str) {
        self.bind(name).imports += 1;
    }

    /// Records a `class` statement binding `name`; `plain_module_class` tells whether it is a
    /// plain module-scope class, which only counts when it is the first binding.
    fn bind_class(&mut self, name: &str, plain_module_class: bool) {
        let binding = self.bind(name);
        binding.plain_module_class = plain_module_class && binding.count == 1;
    }
}

/// The names that stand for the builtins module or its namespace.
#[derive(Default)]
struct Aliases(HashSet<String>);

impl Aliases {
    /// Finds the aliases of `module`, following alias of alias to a fixed point.
    fn of(module: &ModModule) -> Self {
        let mut finder = AliasFinder::default();
        loop {
            let known = finder.aliases.0.len();
            finder.visit_body(&module.body);
            if finder.aliases.0.len() == known {
                return finder.aliases;
            }
        }
    }

    /// Whether `expr` is the builtins module: `builtins`, `__builtins__` or an alias.
    fn is_module(&self, expr: &Expr) -> bool {
        matches!(
            expr,
            Expr::Name(name) if matches!(name.id.as_str(), BUILTINS_MODULE | BUILTINS_NAMESPACE)
                || self.0.contains(name.id.as_str())
        )
    }

    /// Whether `expr` is the builtins namespace: `__builtins__`, an alias, `M.__dict__` or
    /// `vars(M)` for a module `M`.
    fn is_namespace(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Name(name) => {
                name.id.as_str() == BUILTINS_NAMESPACE || self.0.contains(name.id.as_str())
            }
            Expr::Attribute(attribute) => {
                attribute.attr.as_str() == "__dict__" && self.is_module(&attribute.value)
            }
            Expr::Call(call) => match (&*call.func, &*call.arguments.args) {
                (Expr::Name(func), [module]) => {
                    func.id.as_str() == "vars"
                        && call.arguments.keywords.is_empty()
                        && self.is_module(module)
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether a name bound to `value` is an alias.
    fn aliases_value(&self, value: &Expr) -> bool {
        self.is_module(value) || self.is_namespace(value)
    }

    /// Records `target` as an alias when it is a plain name and `value` is aliased.
    fn insert(&mut self, target: &Expr, value: &Expr) {
        if let Expr::Name(name) = target
            && self.aliases_value(value)
        {
            self.0.insert(name.id.to_string());
        }
    }
}

/// Walks a module once and records the aliases it makes.
#[derive(Default)]
struct AliasFinder {
    aliases: Aliases,
}

impl<'a> Visitor<'a> for AliasFinder {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Import(import) => {
                for alias in &import.names {
                    if let Some(asname) = &alias.asname
                        && alias.name.as_str() == BUILTINS_MODULE
                    {
                        self.aliases.0.insert(asname.to_string());
                    }
                }
            }
            Stmt::Assign(assign) => {
                for target in &assign.targets {
                    self.aliases.insert(target, &assign.value);
                }
            }
            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    self.aliases.insert(&assign.target, value);
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Named(named) = expr {
            self.aliases.insert(&named.target, &named.value);
        }
        visitor::walk_expr(self, expr);
    }
}

/// Walks a module and records every binding in `bindings`.
struct Census {
    bindings: ModuleBindings,
    aliases: Aliases,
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

    /// Records a patch of the builtins through the key `key`: the builtin it names when it is a
    /// string literal, every builtin otherwise.
    fn bind_key(&mut self, key: Option<&Expr>) {
        match key {
            Some(Expr::StringLiteral(literal)) => {
                self.bindings.bind(literal.value.to_str());
            }
            _ => self.bindings.rebind_every_builtin(),
        }
    }

    /// Records the builtins a call patches: `setattr` and `delattr` on the builtins module and
    /// the mutating methods of its namespace.
    fn bind_call(&mut self, call: &ExprCall) {
        match (&*call.func, &*call.arguments.args) {
            (Expr::Name(func), [module, rest @ ..])
                if matches!(func.id.as_str(), "setattr" | "delattr")
                    && self.aliases.is_module(module) =>
            {
                self.bind_key(rest.first());
            }
            (Expr::Attribute(method), _)
                if (MUTATING_METHODS.contains(&method.attr.as_str())
                    && self.aliases.is_namespace(&method.value))
                    || (matches!(method.attr.as_str(), "__setattr__" | "__delattr__")
                        && self.aliases.is_module(&method.value)) =>
            {
                self.bindings.rebind_every_builtin();
            }
            _ => {}
        }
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
                    self.bindings.bind_import(bound);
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
                    && self.aliases.is_module(&attribute.value) =>
            {
                self.bindings.bind(attribute.attr.as_str());
                if attribute.attr.as_str() == "__dict__" {
                    self.bindings.rebind_every_builtin();
                }
            }
            Expr::Subscript(subscript)
                if matches!(subscript.ctx, ExprContext::Store | ExprContext::Del)
                    && self.aliases.is_namespace(&subscript.value) =>
            {
                self.bind_key(Some(&subscript.slice));
            }
            Expr::Call(call) => self.bind_call(call),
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
