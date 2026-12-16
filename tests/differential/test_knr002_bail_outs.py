"""KNR002 must leave a chain alone, or apply no Safe fix, when a mechanical `match` would behave differently.

For each behaviour bail-out the naive conversion is shown to differ from the chain on a concrete
input, and knar is shown to keep the chain (or to label its fix Unsafe, applied only with
`--unsafe-fixes`).
"""

import ast
import builtins
import sys
import types

import pytest
from knr002_harness import (
    FIXTURE,
    case_for,
    fix_lines,
    fixed_module,
    fixed_source,
    knar_diagnostics,
    knar_fix,
    module_from_source,
    naive_function,
    naive_match_source,
    original_module,
    run,
    run_function,
)

# The two fixture cases whose Unsafe fix changes what the function does: it is why they are Unsafe.
UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR = ("module_constant_tuple", "alias_of_a_union")

# Inline modules: a chain of three `isinstance` arms and an else on a plain name, whose class
# argument is a `typing` object or whose `isinstance` is not the builtin. Each pairs with an input
# on which the naive `match` answers differently from the chain.
INLINE_MODULES = {
    "typing_union_alias": (
        """\
import typing

T = typing.Union[int, str]


def classify(value):
    if isinstance(value, T):
        return "int or str"
    elif isinstance(value, float):
        return "float"
    elif isinstance(value, bytes):
        return "bytes"
    else:
        return "other"
""",
        1,
    ),
    "typing_sequence": (
        """\
import typing


def classify(value):
    if isinstance(value, typing.Sequence):
        return "sequence"
    elif isinstance(value, float):
        return "float"
    elif isinstance(value, bytes):
        return "bytes"
    else:
        return "other"
""",
        [1],
    ),
    "shadowed_isinstance": (
        """\
import builtins


def isinstance(value, classinfo):
    if value is True and classinfo is int:
        return False
    return builtins.isinstance(value, classinfo)


def classify(value):
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"
    else:
        return "other"
""",
        True,
    ),
}


def function_source(text, name):
    for node in ast.parse(text).body:
        if isinstance(node, ast.FunctionDef) and node.name == name:
            return ast.get_source_segment(text, node)
    raise AssertionError(f"{name} is not defined")


def inline_outcomes(label):
    source, value = INLINE_MODULES[label]
    module = module_from_source(source, f"knr002_inline_{label}")
    chain = run(module, "classify", (value,))
    naive = run_function(naive_function("classify", source), module, (value,))
    return chain, naive


# --- The two fixture cases: the unsafe fix changes behaviour by design -----------------------


@pytest.mark.parametrize("name", UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR)
def test_a_mechanical_match_raises_where_the_chain_answers(name):
    chain = run(original_module(), name, (1,))
    naive = run_function(naive_function(name), original_module(), (1,))

    assert chain.raised is None
    assert chain.returned is not None
    assert naive.raised is not None
    assert naive.raised[0] == "TypeError"


@pytest.mark.parametrize("name", UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR)
def test_knar_leaves_the_function_exactly_as_it_was_without_unsafe_fixes(name):
    before = function_source(FIXTURE.read_text(encoding="utf-8"), name)

    after = function_source(fixed_source(), name)

    assert after == before


@pytest.mark.parametrize("name", UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR)
def test_knar_labels_the_diagnostic_of_the_function_unsafe(name):
    rows = set(case_for(name).chain_lines)

    assert rows
    assert rows <= fix_lines("unsafe")
    assert rows.isdisjoint(fix_lines("safe"))


@pytest.mark.parametrize("name", UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR)
def test_the_unsafe_fix_of_the_function_does_change_what_it_does(name):
    before = run(original_module(), name, (1,))
    after = run(fixed_module(unsafe=True), name, (1,))

    assert after != before
    assert after.raised is not None
    assert after.raised[0] == "TypeError"


# --- A `typing` alias and a shadowed `isinstance`: inline modules ----------------------------


@pytest.mark.parametrize("label", INLINE_MODULES)
def test_a_mechanical_match_answers_differently_from_the_inline_chain(label):
    chain, naive = inline_outcomes(label)

    assert naive != chain


@pytest.mark.parametrize("label", INLINE_MODULES)
def test_knar_reports_the_inline_chain_without_a_safe_fix(label):
    source, _ = INLINE_MODULES[label]

    diagnostics = knar_diagnostics(source)

    assert len(diagnostics) == 1
    assert diagnostics[0]["code"] == "KNR002"
    fix = diagnostics[0].get("fix")
    assert fix is None or fix["applicability"] != "safe"


@pytest.mark.parametrize("label", INLINE_MODULES)
def test_knar_leaves_the_inline_module_as_it_was_without_unsafe_fixes(label):
    source, _ = INLINE_MODULES[label]

    assert knar_fix(source) == source


def test_knar_leaves_a_module_with_a_shadowed_isinstance_as_it_was_even_with_unsafe_fixes():
    source, _ = INLINE_MODULES["shadowed_isinstance"]

    assert knar_fix(source, unsafe=True) == source


# --- Builtins patched through `__builtins__`: inline modules run on a private builtins copy ---

# The chain is the same in every module: three `isinstance` arms on `int`, `str`, `float` and an
# else. Each module patches a builtin through `__builtins__` (directly or through an alias), and
# each pairs with an input on which the naive `match` answers differently from the chain.
BUILTINS_CHAIN = """\


def classify(value):
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"
    else:
        return "other"
"""

# `int` replaced by a tuple: the chain still answers, while `case int():` raises `TypeError` since
# `int` is no longer a class. knar must label the fix Unsafe (one builtin name bound).
PATCHED_INT_MODULES = {
    "builtins_subscript_int": (
        '__builtins__["int"] = (bool, str)\n' + BUILTINS_CHAIN,
        True,
    ),
    "builtins_alias_subscript_int": (
        'namespace = __builtins__\nnamespace["int"] = (bool, str)\n' + BUILTINS_CHAIN,
        True,
    ),
}

# `isinstance` replaced: the chain calls the fake, while `case` runs the built-in check. knar must
# apply no fix at all (DisplayOnly), even with `--unsafe-fixes`.
PATCHED_ISINSTANCE_MODULES = {
    "builtins_rebound_to_a_new_dict": (
        "import builtins\n"
        '__builtins__ = {**vars(builtins), "isinstance": lambda value, cls: cls is float}\n'
        + BUILTINS_CHAIN,
        1,
    ),
    "builtins_subscript_isinstance": (
        '__builtins__["isinstance"] = lambda value, cls: cls is float\n' + BUILTINS_CHAIN,
        1,
    ),
}

PATCHED_MODULES = {**PATCHED_INT_MODULES, **PATCHED_ISINSTANCE_MODULES}

# The real builtins these modules patch, taken before any of them runs.
REAL_BUILTINS = {name: vars(builtins)[name] for name in ("int", "str", "float", "isinstance")}


def isolated_module(source, name):
    """Run `source` as module `name` whose `__builtins__` is a private copy of the builtins dict.

    `module_from_source` imports the text, so its `__builtins__` would be the real builtins dict and
    `__builtins__["int"] = ...` would patch the builtins of the whole pytest process. Here a store
    reaches only the copy, and a rebinding of `__builtins__` only this module.
    """
    module = types.ModuleType(name)
    module.__dict__["__builtins__"] = dict(vars(builtins))
    exec(compile(source, f"<{name}>", "exec"), module.__dict__)  # noqa: S102 - test input
    return module


def isolated_naive_function(source, name):
    """`naive_function("classify", source)`, run on a private builtins copy like `isolated_module`."""
    namespace = {"__name__": name, "__builtins__": dict(vars(builtins))}
    exec(compile(source, f"<{name}>", "exec"), namespace)  # noqa: S102 - test input
    naive = naive_match_source("classify", source)
    exec(compile(naive, f"<naive {name}>", "exec"), namespace)  # noqa: S102 - test input
    return namespace["classify"]


def assert_real_builtins_intact():
    for name, value in REAL_BUILTINS.items():
        assert vars(builtins)[name] is value, f"builtins.{name} was patched by a test module"


def patched_outcomes(label):
    source, value = PATCHED_MODULES[label]
    module = isolated_module(source, f"knr002_patched_{label}")
    chain = run(module, "classify", (value,))
    naive = run_function(isolated_naive_function(source, f"knr002_naive_{label}"), module, (value,))
    assert_real_builtins_intact()
    return chain, naive


@pytest.mark.parametrize("label", PATCHED_MODULES)
def test_a_patched_builtins_module_runs_on_a_private_copy_of_the_builtins(label):
    source, _ = PATCHED_MODULES[label]

    module = isolated_module(source, f"knr002_isolation_{label}")

    assert module.__dict__["__builtins__"] is not vars(builtins)
    assert_real_builtins_intact()


@pytest.mark.parametrize("label", PATCHED_INT_MODULES)
def test_a_mechanical_match_raises_where_the_chain_on_a_patched_int_answers(label):
    chain, naive = patched_outcomes(label)

    assert chain.raised is None
    assert chain.returned == repr("int")
    assert naive.raised is not None
    assert naive.raised[0] == "TypeError"


@pytest.mark.parametrize("label", PATCHED_ISINSTANCE_MODULES)
def test_a_mechanical_match_answers_differently_from_the_chain_on_a_patched_isinstance(label):
    chain, naive = patched_outcomes(label)

    assert chain.returned == repr("float")
    assert naive.returned == repr("int")


@pytest.mark.parametrize("label", PATCHED_INT_MODULES)
def test_knar_labels_the_chain_on_a_patched_int_unsafe(label):
    source, _ = PATCHED_INT_MODULES[label]

    diagnostics = knar_diagnostics(source)

    assert len(diagnostics) == 1
    assert diagnostics[0]["fix"] is not None
    assert diagnostics[0]["fix"]["applicability"] == "unsafe"


@pytest.mark.parametrize("label", PATCHED_INT_MODULES)
def test_knar_leaves_a_module_with_a_patched_int_as_it_was_without_unsafe_fixes(label):
    source, _ = PATCHED_INT_MODULES[label]

    assert knar_fix(source) == source


@pytest.mark.parametrize("label", PATCHED_ISINSTANCE_MODULES)
def test_knar_gives_the_chain_on_a_patched_isinstance_a_display_only_fix(label):
    source, _ = PATCHED_ISINSTANCE_MODULES[label]

    diagnostics = knar_diagnostics(source)

    assert len(diagnostics) == 1
    assert diagnostics[0]["fix"] is not None
    assert diagnostics[0]["fix"]["applicability"] == "display-only"


@pytest.mark.parametrize("unsafe", [False, True], ids=["fix", "unsafe_fixes"])
@pytest.mark.parametrize("label", PATCHED_ISINSTANCE_MODULES)
def test_knar_leaves_a_module_with_a_patched_isinstance_as_it_was(label, unsafe):
    source, _ = PATCHED_ISINSTANCE_MODULES[label]

    assert knar_fix(source, unsafe=unsafe) == source


# --- A property subject: `obj.kind` is read once by a `match`, once per arm by the chain -------

# The fixture functions whose subject is an attribute of a parameter, and so Unsafe to fix.
ATTRIBUTE_SUBJECTS = [
    "attribute_subject",
    "deep_attribute_subject",
    "parenthesised_attribute_subject",
    "partial_attribute_subject",
    "from_import_attribute_subject",
    "nested_module_attribute_subject",
]


class ReadsDifferently:
    """`kind` is a property that answers the next value of `reads` on every read."""

    def __init__(self, *reads):
        self._reads = iter(reads)

    @property
    def kind(self):
        return next(self._reads)


def test_a_mechanical_match_answers_differently_from_the_chain_on_a_property_subject():
    # The chain reads `kind` per arm: 1.5 is not an int, then "s" is the second arm's value.
    chain = run(original_module(), "attribute_subject", (ReadsDifferently(1.5, "s", 2),))
    naive = run_function(
        naive_function("attribute_subject"),
        original_module(),
        (ReadsDifferently(1.5, "s", 2),),
    )

    assert chain.returned == repr("str")
    assert naive.returned == repr(None)
    assert naive != chain


@pytest.mark.parametrize("name", ATTRIBUTE_SUBJECTS)
def test_knar_labels_the_fix_of_an_attribute_subject_unsafe(name):
    rows = set(case_for(name).chain_lines)

    assert rows
    assert rows <= fix_lines("unsafe")
    assert rows.isdisjoint(fix_lines("safe"))


@pytest.mark.parametrize("name", ATTRIBUTE_SUBJECTS)
def test_knar_leaves_a_function_with_an_attribute_subject_exactly_as_it_was_without_unsafe_fixes(
    name,
):
    before = function_source(FIXTURE.read_text(encoding="utf-8"), name)

    after = function_source(fixed_source(), name)

    assert after == before


# --- The imported-module subset of attribute subjects: `M.a` stays Safe --------------------------

MODULE_ATTRIBUTE_CHAIN = """\
def classify({parameter}):
{prefix}    if isinstance(sys.platform, int):
        return "int"
    elif isinstance(sys.platform, str):
        return "str"
    elif isinstance(sys.platform, (list, tuple)):
        return "sequence"
"""


def module_attribute_source(imports, *, parameter="", prefix="", after=""):
    chain = MODULE_ATTRIBUTE_CHAIN.format(parameter=parameter, prefix=prefix)
    return f"{imports}\n\n{chain}{after}"


# A module that binds `sys` only by plain `import` keeps a Safe fix; every other binding of the
# name, at any scope, makes the subject something syntax cannot vouch for.
MODULE_ATTRIBUTE_SOURCES = {
    "imported": (module_attribute_source("import sys"), "safe"),
    "imported_twice": (module_attribute_source("import sys\nimport sys"), "safe"),
    "rebound_by_an_assignment": (module_attribute_source("import sys\n\nsys = object()"), "unsafe"),
    "rebound_by_a_for": (
        module_attribute_source("import sys\n\nfor sys in ():\n    pass"),
        "unsafe",
    ),
    "rebound_by_a_from_import": (
        module_attribute_source("import sys\nfrom os import path as sys"),
        "unsafe",
    ),
    "rebound_by_a_star_import": (module_attribute_source("import sys\nfrom os import *"), "unsafe"),
    "deleted": (module_attribute_source("import sys\n\ndel sys"), "unsafe"),
    "assigned_through_global": (
        module_attribute_source(
            "import sys",
            after="\n\ndef reset():\n    global sys\n    sys = None\n",
        ),
        "unsafe",
    ),
    "a_parameter_of_the_function": (
        module_attribute_source("import sys", parameter="sys"),
        "unsafe",
    ),
    "a_local_of_the_function": (
        module_attribute_source("import sys", prefix="    sys = object()\n"),
        "unsafe",
    ),
}


@pytest.mark.parametrize("label", MODULE_ATTRIBUTE_SOURCES)
def test_the_fix_of_a_module_attribute_subject_is_safe_only_when_the_module_is_bound_by_import(
    label,
):
    source, applicability = MODULE_ATTRIBUTE_SOURCES[label]

    diagnostics = knar_diagnostics(source)

    assert len(diagnostics) == 1
    assert diagnostics[0]["fix"]["applicability"] == applicability


@pytest.mark.parametrize("label", MODULE_ATTRIBUTE_SOURCES)
def test_knar_applies_the_fix_of_a_module_attribute_subject_without_unsafe_fixes_only_if_safe(
    label,
):
    source, applicability = MODULE_ATTRIBUTE_SOURCES[label]

    changed = knar_fix(source) != source

    assert changed == (applicability == "safe")


# --- What Safe means: the `isinstance` checks of the chain do not rebind the subject -----------

# A name subject keeps a Safe fix by decision, under one assumption written in "What Safe means"
# (knar-build-guide.md section 6): the checks of the chain do not rebind the subject. Each module
# below breaks it with a `__class__` property, which `isinstance` reads when the type of the
# subject is not a subclass of the class (a metaclass `__instancecheck__` on the checked class
# itself would make the fix Unsafe, one inherited from a base class does not; see the
# `inherited_metaclass` module below): the check of the first arm rebinds `subject` to "text". The
# chain reads `subject` again for its second arm and finds a str; a `match` reads it once.
REBINDING_CHAIN = """\
    if isinstance(subject, bytes):
        return "bytes"
    elif isinstance(subject, str):
        return "str"
    elif isinstance(subject, int):
        return "int"
    else:
        return "other"
"""

REBINDING_MODULES = {
    "global": (
        """\
class Rebinding:
    @property
    def __class__(self):
        global subject
        subject = "text"
        return object


subject = None


def classify():
"""
        + REBINDING_CHAIN
        + """

def scenario():
    global subject
    subject = Rebinding()
    return classify()
"""
    ),
    "nonlocal": (
        """\
def scenario():
    subject = None

    class Rebinding:
        @property
        def __class__(self):
            nonlocal subject
            subject = "text"
            return object

    subject = Rebinding()
"""
        + REBINDING_CHAIN
    ),
    "f_locals": (
        """\
import sys


class Rebinding:
    @property
    def __class__(self):
        sys._getframe(1).f_locals["subject"] = "text"
        return object


def scenario():
    subject = Rebinding()
"""
        + REBINDING_CHAIN
    ),
}

REBINDING_LABELS = [
    "global",
    "nonlocal",
    pytest.param(
        "f_locals",
        marks=pytest.mark.skipif(
            sys.version_info < (3, 13),
            reason="a write to f_locals reaches the fast locals only from Python 3.13 (PEP 667)",
        ),
    ),
]


def rebinding_outcomes(label):
    source = REBINDING_MODULES[label]
    original = module_from_source(source, f"knr002_rebinding_{label}")
    fixed = module_from_source(knar_fix(source), f"knr002_rebinding_{label}_fixed")
    return run(original, "scenario", ()), run(fixed, "scenario", ())


@pytest.mark.parametrize("label", REBINDING_LABELS)
def test_safe_fix_assumes_the_checks_do_not_rebind_the_subject_so_the_fixed_function_differs(label):
    """The documented assumption of a Safe fix ("What Safe means", knar-build-guide.md section 6).

    A `__class__` that rebinds the subject is the case it excludes: the chain and its fix answer
    differently. The test names the contract, so a change to it is deliberate."""
    chain, fixed = rebinding_outcomes(label)

    assert chain.returned == repr("str")
    assert fixed.returned == repr("other")
    assert fixed != chain


@pytest.mark.parametrize("label", list(REBINDING_MODULES))
def test_safe_fix_assumes_the_checks_do_not_rebind_the_subject_and_knar_gives_a_safe_fix(label):
    """A name subject is Safe at every scope, by decision (B1): see "What Safe means",
    knar-build-guide.md section 6."""
    source = REBINDING_MODULES[label]

    diagnostics = knar_diagnostics(source)

    assert len(diagnostics) == 1
    assert diagnostics[0]["fix"]["applicability"] == "safe"
    assert knar_fix(source) != source


# --- A mutating `__instancecheck__`: the same checks run in the same order -----------------------

# `case C():` asks `isinstance(subject, C)` exactly as the arm does, so a metaclass that counts the
# checks and appends to an unrelated list sees the same calls from the chain and from the `match`.
# In this module the metaclass is on each checked class itself, so knar's fix is Unsafe: the test
# runs the unsafe fix. When the metaclass comes from a base class (`INHERITED_INSTANCECHECK_MODULE`
# below) the checked classes are safe classes and the fix is Safe.
INSTANCECHECK_MODULE = """\
EVENTS = []


class Meta(type):
    checks = 0

    def __instancecheck__(cls, instance):
        Meta.checks += 1
        EVENTS.append((cls.__name__, type(instance).__name__))
        return super().__instancecheck__(instance)


class Circle(metaclass=Meta):
    pass


class Square(metaclass=Meta):
    pass


class Triangle(metaclass=Meta):
    pass


def classify(value):
    if isinstance(value, Circle):
        return "circle"
    elif isinstance(value, Square):
        return "square"
    elif isinstance(value, Triangle):
        return "triangle"
    else:
        return "other"
"""

INSTANCECHECK_SUBJECTS = ["Circle", "Square", "Triangle", "int"]


INHERITED_INSTANCECHECK_MODULE = (
    INSTANCECHECK_MODULE.replace(
        "class Circle(metaclass=Meta):",
        "class Base(metaclass=Meta):\n    pass\n\n\nclass Circle(Base):",
    )
    .replace("class Square(metaclass=Meta):", "class Square(Base):")
    .replace("class Triangle(metaclass=Meta):", "class Triangle(Base):")
)


def watched(namespace, function, kind):
    """`function` on a new instance of `kind` (an int for "int"), with the result, the number of
    `__instancecheck__` calls and the events they appended."""
    namespace["EVENTS"].clear()
    namespace["Meta"].checks = 0
    subject = 5 if kind == "int" else namespace[kind]()
    result = function(subject)
    return result, namespace["Meta"].checks, list(namespace["EVENTS"])


def instancecheck_runs(kind, source=INSTANCECHECK_MODULE, unsafe=True, label="instancecheck"):
    original = module_from_source(source, f"knr002_{label}")
    fixed = module_from_source(knar_fix(source, unsafe=unsafe), f"knr002_{label}_fixed")
    naive = naive_function("classify", source)
    return {
        "chain": watched(vars(original), original.classify, kind),
        "fixed": watched(vars(fixed), fixed.classify, kind),
        "naive": watched(naive.__globals__, naive, kind),
    }


def test_the_unsafe_fix_of_a_chain_on_classes_with_a_metaclass_is_applied():
    assert knar_fix(INSTANCECHECK_MODULE, unsafe=True) != INSTANCECHECK_MODULE
    assert knar_fix(INSTANCECHECK_MODULE) == INSTANCECHECK_MODULE


@pytest.mark.parametrize("kind", INSTANCECHECK_SUBJECTS)
def test_the_chain_and_a_mechanical_match_check_the_same_classes_in_the_same_order(kind):
    runs = instancecheck_runs(kind)

    assert runs["naive"] == runs["chain"]


def test_the_checks_of_a_chain_that_reaches_its_else_are_counted_and_logged():
    result, checks, events = instancecheck_runs("int")["chain"]

    assert result == "other"
    assert checks == 3
    assert events == [("Circle", "int"), ("Square", "int"), ("Triangle", "int")]


@pytest.mark.parametrize("kind", INSTANCECHECK_SUBJECTS)
def test_the_unsafe_fixed_chain_has_the_result_and_the_side_effects_of_the_chain(kind):
    runs = instancecheck_runs(kind)

    assert runs["fixed"] == runs["chain"]


# --- The same, with the metaclass inherited from a base class: a Safe fix ------------------------


def test_the_fix_of_a_chain_on_classes_that_inherit_a_metaclass_is_safe_and_applied():
    diagnostics = knar_diagnostics(INHERITED_INSTANCECHECK_MODULE)

    assert "class Base(metaclass=Meta)" in INHERITED_INSTANCECHECK_MODULE
    assert "class Circle(Base)" in INHERITED_INSTANCECHECK_MODULE
    assert len(diagnostics) == 1
    assert diagnostics[0]["fix"]["applicability"] == "safe"
    assert knar_fix(INHERITED_INSTANCECHECK_MODULE) != INHERITED_INSTANCECHECK_MODULE


@pytest.mark.parametrize("kind", INSTANCECHECK_SUBJECTS)
def test_the_chain_and_a_mechanical_match_check_the_same_inherited_metaclass_classes_in_the_same_order(
    kind,
):
    runs = instancecheck_runs(kind, INHERITED_INSTANCECHECK_MODULE, False, "inherited_check")

    assert runs["naive"] == runs["chain"]


@pytest.mark.parametrize("kind", INSTANCECHECK_SUBJECTS)
def test_the_safe_fixed_chain_on_an_inherited_metaclass_has_the_result_and_the_side_effects_of_the_chain(
    kind,
):
    runs = instancecheck_runs(kind, INHERITED_INSTANCECHECK_MODULE, False, "inherited_check")

    assert runs["fixed"] == runs["chain"]
    # An exact instance of the class a check names is answered without `__instancecheck__`.
    assert runs["chain"][1] == {"Circle": 0, "Square": 1, "Triangle": 2, "int": 3}[kind]


# A class that inherits a metaclass whose `__instancecheck__` rebinds the subject: the first arm's
# check rebinds `subject` to "text", so the chain finds a str in its second arm where a `match`,
# reading 5 once, reaches `int()`.
INHERITED_REBINDING_MODULE = """\
class Meta(type):
    def __instancecheck__(cls, instance):
        global subject
        subject = "text"
        return False


class Base(metaclass=Meta):
    pass


class Circle(Base):
    pass


subject = None


def classify():
    if isinstance(subject, Circle):
        return "circle"
    elif isinstance(subject, str):
        return "str"
    elif isinstance(subject, int):
        return "int"
    else:
        return "other"


def scenario():
    global subject
    subject = 5
    return classify()
"""


def test_safe_fix_assumes_the_checks_do_not_rebind_the_subject_so_an_inherited_instancecheck_differs():
    """The documented assumption of a Safe fix ("What Safe means", knar-build-guide.md section 6).

    A metaclass inherited from a base class does not make the fix Unsafe, and its
    `__instancecheck__` may rebind the subject: the chain and its fix answer differently. The test
    names the contract, so a change to it is deliberate."""
    source = INHERITED_REBINDING_MODULE
    original = module_from_source(source, "knr002_inherited_rebinding")
    fixed = module_from_source(knar_fix(source), "knr002_inherited_rebinding_fixed")

    chain, after = run(original, "scenario", ()), run(fixed, "scenario", ())

    assert chain.returned == repr("str")
    assert after.returned == repr("int")
    assert after != chain


def test_safe_fix_assumes_the_checks_do_not_rebind_the_subject_and_knar_gives_an_inherited_instancecheck_a_safe_fix():
    """Safe by decision (B1): see "What Safe means", knar-build-guide.md section 6."""
    source = INHERITED_REBINDING_MODULE

    diagnostics = knar_diagnostics(source)

    assert len(diagnostics) == 1
    assert diagnostics[0]["fix"]["applicability"] == "safe"
    assert knar_fix(source) != source
