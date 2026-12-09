"""KNR002 must leave a chain alone, or apply no Safe fix, when a mechanical `match` would behave differently.

For each behaviour bail-out the naive conversion is shown to differ from the chain on a concrete
input, and knar is shown to keep the chain (or to label its fix Unsafe, applied only with
`--unsafe-fixes`).
"""

import ast
import builtins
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
