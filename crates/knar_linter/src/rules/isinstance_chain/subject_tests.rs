//! Tests of the fix verdict of KNR002 by the shape of the subject. A chain on a name keeps the
//! verdict of its classes. A chain on an attribute chain (`self.kind`, `a.b.c`) gets `Unsafe`,
//! because `match` reads the subject once where the chain reads it in every arm and an attribute
//! may be a property. The one exception is `M.a`, one attribute of a name that every binding of the
//! module binds with a plain `import` (and no star import, `global M` or `del M`): `Safe`. The
//! prefix of a partial chain follows the same rule.

use std::path::Path;

use knar_diagnostics::{Applicability, Diagnostic};
use knar_python::parser::parse_module;

use crate::{FixResult, LinterSettings, fix_source, lint_source};

// Helpers

const CODE: &str = "KNR002";

/// The KNR002 diagnostics of `source`; the source must have no syntax error.
fn knr001(source: &str) -> Vec<Diagnostic> {
    let diagnostics = lint_source(Path::new("a.py"), source, &LinterSettings::default());
    if let Some(error) = diagnostics.iter().find(|d| d.kind.code().is_none()) {
        panic!("a syntax error is not expected, got {error:?} in:\n{source}");
    }
    diagnostics
        .into_iter()
        .filter(|d| d.kind.code().is_some_and(|code| code.as_str() == CODE))
        .collect()
}

fn fixed(source: &str, unsafe_fixes: bool) -> FixResult {
    fix_source(
        Path::new("a.py"),
        source,
        &LinterSettings::default(),
        unsafe_fixes,
    )
}

/// The only KNR002 diagnostic of `source`.
fn only_diagnostic(source: &str) -> Diagnostic {
    let mut diagnostics = knr001(source);
    if diagnostics.len() != 1 {
        panic!("one diagnostic is expected, got {diagnostics:?} for:\n{source}");
    }
    diagnostics.remove(0)
}

/// The applicability of the fix of the only KNR002 diagnostic of `source`; `None` for no fix.
fn applicability_of(source: &str) -> Option<Applicability> {
    only_diagnostic(source)
        .fix
        .as_ref()
        .map(|fix| fix.applicability())
}

/// What `fix_source` does with a fix of the given applicability: a safe fix is applied by
/// default, an unsafe one only with `unsafe_fixes`, a display-only one never.
fn assert_application(source: &str, applicability: Applicability) {
    let by_default = fixed(source, false);
    let with_unsafe = fixed(source, true);
    assert_eq!(by_default.introduced_syntax_error, None, "for:\n{source}");
    assert_eq!(with_unsafe.introduced_syntax_error, None, "for:\n{source}");
    let (default_count, unsafe_count) = match applicability {
        Applicability::Safe => (1, 1),
        Applicability::Unsafe => (0, 1),
        Applicability::DisplayOnly => (0, 0),
    };
    assert_eq!(by_default.fixed, default_count, "by default for:\n{source}");
    assert_eq!(
        with_unsafe.fixed, unsafe_count,
        "with unsafe fixes for:\n{source}"
    );
    if default_count == 0 {
        assert_eq!(by_default.source, source);
    }
    if unsafe_count == 0 {
        assert_eq!(with_unsafe.source, source);
    }
}

fn assert_applicability(source: &str, expected: Applicability) {
    assert_eq!(applicability_of(source), Some(expected), "for:\n{source}");
    assert_application(source, expected);
}

fn assert_safe(source: &str) {
    assert_applicability(source, Applicability::Safe);
}

fn assert_unsafe(source: &str) {
    assert_applicability(source, Applicability::Unsafe);
}

/// `source` is reported once with a fix of the given applicability whose one edit turns it into
/// `expected`, a source that parses; `fix_source` applies it only as the applicability allows.
fn assert_rewrite(source: &str, applicability: Applicability, expected: &str) {
    let diagnostic = only_diagnostic(source);
    let fix = diagnostic
        .fix
        .as_ref()
        .unwrap_or_else(|| panic!("a fix is expected on {diagnostic:?} in:\n{source}"));
    assert_eq!(fix.applicability(), applicability, "for:\n{source}");
    let [edit] = fix.edits() else {
        panic!("the fix holds exactly one edit, got {:?}", fix.edits());
    };
    let (start, end) = (
        usize::from(edit.range.start()),
        usize::from(edit.range.end()),
    );
    let result = format!("{}{}{}", &source[..start], edit.content, &source[end..]);
    assert_eq!(result, expected, "the rewrite of:\n{source}");
    if let Err(error) = parse_module(&result) {
        panic!("the result does not parse ({error:?}):\n{result}");
    }
    assert_application(source, applicability);
    let applied = fixed(source, applicability != Applicability::Safe);
    assert_eq!(applied.source, expected, "the applied fix of:\n{source}");
}

/// A chain of two `isinstance` arms and an `else` on `subject`.
fn chain_on(subject: &str) -> String {
    format!(
        "if isinstance({subject}, int):
    a()
elif isinstance({subject}, str):
    b()
else:
    c()
"
    )
}

fn match_on(subject: &str) -> String {
    format!(
        "match {subject}:
    case int():
        a()
    case str():
        b()
    case _:
        c()
"
    )
}

/// A partial chain: two arms that fit and a third that does not.
fn partial_on(subject: &str) -> String {
    format!(
        "if isinstance({subject}, int):
    a()
elif isinstance({subject}, str):
    b()
elif {subject} is None:
    c()
"
    )
}

fn partial_match_on(subject: &str) -> String {
    format!(
        "match {subject}:
    case int():
        a()
    case str():
        b()
    case _:
        if {subject} is None:
            c()
"
    )
}

/// `source` with every line one level deeper.
fn indented(source: &str) -> String {
    source
        .lines()
        .map(|line| format!("    {line}\n"))
        .collect::<String>()
}

/// The chain on `subject` at the top of a function `f` that has the given parameters, after
/// the `before` lines of its body.
fn in_function(parameters: &str, before: &str, chain: &str) -> String {
    format!(
        "import sys\ndef f({parameters}):\n{}{}",
        indented(before),
        indented(chain)
    )
}

// An attribute chain is not proven

#[test]
fn an_attribute_subject_gets_an_unsafe_fix() {
    assert_rewrite(
        &chain_on("obj.kind"),
        Applicability::Unsafe,
        &match_on("obj.kind"),
    );
}

#[test]
fn an_attribute_subject_in_a_method_gets_an_unsafe_fix() {
    let source = format!(
        "class C:\n    def f(self):\n{}",
        indented(&indented(&chain_on("self.kind")))
    );
    let expected = format!(
        "class C:\n    def f(self):\n{}",
        indented(&indented(&match_on("self.kind")))
    );
    assert_rewrite(&source, Applicability::Unsafe, &expected);
}

#[test]
fn a_deep_attribute_subject_gets_an_unsafe_fix() {
    assert_rewrite(
        &chain_on("obj.left.kind"),
        Applicability::Unsafe,
        &match_on("obj.left.kind"),
    );
}

#[test]
fn a_parenthesised_attribute_subject_gets_an_unsafe_fix() {
    let source = "if isinstance((obj).kind, int):\n    a()\nelif isinstance(obj.kind, str):\n    b()\nelse:\n    c()\n";
    assert_rewrite(source, Applicability::Unsafe, &match_on("obj.kind"));
}

#[test]
fn an_attribute_subject_with_a_class_that_is_not_proven_stays_unsafe() {
    let source = "if isinstance(obj.kind, int):\n    a()\nelif isinstance(obj.kind, Shape):\n    b()\nelse:\n    c()\n";
    assert_unsafe(source);
}

#[test]
fn a_name_subject_keeps_its_safe_fix() {
    assert_rewrite(&chain_on("x"), Applicability::Safe, &match_on("x"));
    assert_safe(&in_function("x", "", &chain_on("x")));
}

#[test]
fn the_prefix_of_a_partial_chain_on_an_attribute_subject_gets_an_unsafe_fix() {
    assert_rewrite(
        &partial_on("obj.kind"),
        Applicability::Unsafe,
        &partial_match_on("obj.kind"),
    );
    assert_unsafe(&partial_on("obj.left.kind"));
}

#[test]
fn the_prefix_of_a_partial_chain_on_a_name_subject_keeps_its_safe_fix() {
    assert_rewrite(
        &partial_on("x"),
        Applicability::Safe,
        &partial_match_on("x"),
    );
}

// One attribute of an imported module is proven

#[test]
fn an_attribute_of_an_imported_module_gets_a_safe_fix() {
    let source = format!("import sys\n{}", chain_on("sys.argv"));
    let expected = format!("import sys\n{}", match_on("sys.argv"));
    assert_rewrite(&source, Applicability::Safe, &expected);
}

#[test]
fn an_attribute_of_a_module_imported_under_an_alias_gets_a_safe_fix() {
    let source = format!("import os.path as osp\n{}", chain_on("osp.sep"));
    let expected = format!("import os.path as osp\n{}", match_on("osp.sep"));
    assert_rewrite(&source, Applicability::Safe, &expected);
    assert_safe(&format!("import os as osp\n{}", chain_on("osp.sep")));
}

#[test]
fn an_attribute_of_a_submodule_import_gets_a_safe_fix() {
    assert_safe(&format!("import os.path\n{}", chain_on("os.name")));
    assert_safe(&format!("import os, sys\n{}", chain_on("sys.argv")));
}

#[test]
fn an_attribute_of_an_imported_module_in_a_function_gets_a_safe_fix() {
    let source = format!("import os\ndef f():\n{}", indented(&chain_on("os.name")));
    let expected = format!("import os\ndef f():\n{}", indented(&match_on("os.name")));
    assert_rewrite(&source, Applicability::Safe, &expected);
}

#[test]
fn an_attribute_of_a_module_imported_twice_gets_a_safe_fix() {
    assert_safe(&format!("import sys\nimport sys\n{}", chain_on("sys.argv")));
    assert_safe(&in_function("", "import sys\n", &chain_on("sys.argv")));
}

#[test]
fn the_prefix_of_a_partial_chain_on_an_attribute_of_an_imported_module_gets_a_safe_fix() {
    let source = format!("import sys\n{}", partial_on("sys.argv"));
    let expected = format!("import sys\n{}", partial_match_on("sys.argv"));
    assert_rewrite(&source, Applicability::Safe, &expected);
}

// An attribute of a name that is not only an import is not proven

#[test]
fn an_attribute_of_a_from_import_gets_an_unsafe_fix() {
    assert_unsafe(&format!("from os import path\n{}", chain_on("path.sep")));
    assert_unsafe(&format!("from m import sys\n{}", chain_on("sys.argv")));
}

#[test]
fn two_attributes_of_an_imported_module_get_an_unsafe_fix() {
    assert_unsafe(&format!("import sys\n{}", chain_on("sys.flags.optimize")));
}

#[test]
fn an_attribute_of_a_name_that_is_never_imported_gets_an_unsafe_fix() {
    assert_unsafe(&chain_on("sys.argv"));
    assert_unsafe(&format!("import os\n{}", chain_on("sys.argv")));
}

#[test]
fn another_binding_of_the_module_name_anywhere_gets_an_unsafe_fix() {
    for binding in [
        "sys = None\n",
        "sys += 1\n",
        "for sys in x:\n    pass\n",
        "def g(sys):\n    pass\n",
        "def g():\n    sys = 1\n",
        "def g():\n    global sys\n    sys = 1\n",
        "def g():\n    global sys\n",
        "del sys\n",
        "with a as sys:\n    pass\n",
        "try:\n    pass\nexcept E as sys:\n    pass\n",
        "(sys := 1)\n",
        "class sys:\n    pass\n",
        "def sys():\n    pass\n",
        "h = lambda sys: sys\n",
        "h = [sys for sys in x]\n",
        "match v:\n    case sys:\n        pass\n",
        "match v:\n    case [*sys]:\n        pass\n",
        "match v:\n    case {**sys}:\n        pass\n",
        "match v:\n    case 1 as sys:\n        pass\n",
        "match v:\n    case P(x=sys):\n        pass\n",
        "def f[sys]():\n    pass\n",
        "class C[sys]:\n    pass\n",
        "type sys = int\n",
        "def g():\n    sys = 1\n    def h():\n        nonlocal sys\n        sys = 2\n",
        "sys: int\n",
        "try:\n    pass\nexcept* E as sys:\n    pass\n",
        "def g():\n    import sys\n    sys = 1\n",
        "from m import sys\n",
    ] {
        let source = format!("import sys\n{binding}{}", chain_on("sys.argv"));
        assert_unsafe(&source);
        let after = format!("import sys\n{}{binding}", chain_on("sys.argv"));
        assert_unsafe(&after);
    }
}

#[test]
fn a_star_import_anywhere_gets_an_unsafe_fix() {
    assert_unsafe(&format!(
        "import sys\nfrom m import *\n{}",
        chain_on("sys.argv")
    ));
    assert_unsafe(&format!(
        "import sys\n{}from m import *\n",
        chain_on("sys.argv")
    ));
}

#[test]
fn a_module_name_that_is_a_parameter_of_the_function_gets_an_unsafe_fix() {
    assert_unsafe(&in_function("sys", "", &chain_on("sys.argv")));
    assert_unsafe(&in_function("*, sys=None", "", &chain_on("sys.argv")));
}

#[test]
fn a_module_name_that_is_a_local_of_the_function_gets_an_unsafe_fix() {
    assert_unsafe(&in_function("", "sys = get()\n", &chain_on("sys.argv")));
}

#[test]
fn the_prefix_of_a_partial_chain_on_a_rebound_module_name_gets_an_unsafe_fix() {
    assert_unsafe(&format!(
        "import sys\nsys = None\n{}",
        partial_on("sys.argv")
    ));
    assert_unsafe(&partial_on("sys.argv"));
    assert_unsafe(&format!("import sys\n{}", partial_on("sys.flags.optimize")));
}

// A fix that is not safe is left as it is

#[test]
fn a_shape_with_no_safe_fix_keeps_its_verdict_on_an_attribute_subject() {
    let shapes: [fn(&str) -> String; 3] = [
        |s| {
            format!(
                "if isinstance({s}, int): a()\nelif isinstance({s}, str):\n    b()\nelse:\n    c()\n"
            )
        },
        |s| {
            format!(
                "isinstance = f\nif isinstance({s}, int):\n    a()\nelif isinstance({s}, str):\n    b()\nelse:\n    c()\n"
            )
        },
        |s| {
            format!(
                "if isinstance({s}, int):\n    a()\nelif isinstance({s}, Shape):\n    b()\nelse:\n    c()\n"
            )
        },
    ];
    for shape in shapes {
        let by_name = applicability_of(&shape("x"));
        assert_ne!(by_name, Some(Applicability::Safe), "{}", shape("x"));
        assert_eq!(
            applicability_of(&shape("obj.kind")),
            by_name,
            "{}",
            shape("obj.kind")
        );
        assert_eq!(
            applicability_of(&format!("import sys\n{}", shape("sys.argv"))),
            by_name,
            "{}",
            shape("sys.argv")
        );
    }
}

#[test]
fn a_body_on_the_header_line_of_an_attribute_subject_stays_display_only() {
    let source = "if isinstance(obj.kind, int): a()\nelif isinstance(obj.kind, str):\n    b()\nelse:\n    c()\n";
    assert_applicability(source, Applicability::DisplayOnly);
    let source = "import sys\nif isinstance(sys.argv, int): a()\nelif isinstance(sys.argv, str):\n    b()\nelse:\n    c()\n";
    assert_applicability(source, Applicability::DisplayOnly);
}

#[test]
fn a_rebound_isinstance_on_an_attribute_subject_stays_display_only() {
    let source = format!("isinstance = f\n{}", chain_on("obj.kind"));
    assert_applicability(&source, Applicability::DisplayOnly);
}
