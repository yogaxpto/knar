"""KNR002 must leave a chain alone, or apply no Safe fix, when a mechanical `match` would behave differently.

For each behaviour bail-out the naive conversion is shown to differ from the chain on a concrete
input, and knar is shown to keep the chain (or to label its fix Unsafe, applied only with
`--unsafe-fixes`).
"""

import ast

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
