"""KNR001's dict dispatch fix must not change what a fixture function does, on safe inputs.

Every function whose chain knar rewrites with `--fix --unsafe-fixes --target-version py39` is run
before and after on generated inputs (hashable, `__hash__` agreeing with `__eq__`) and on every
literal its chains compare: the return value, the exception and the calls made must be identical.
The inputs where the dispatch does differ are in `test_knr001_dispatch_differs`. Also here: every
expected chain really became a dict dispatch, every fixed output parses (as Python 3.8 too), and a
second fix changes nothing.
"""

import ast
from itertools import product

import differential_harness as shared
import pytest
from hypothesis import given
from hypothesis import strategies as st
from knr001_dispatch_harness import (
    RULE,
    arguments_for,
    chain_values,
    expect_cases,
    fixable_cases,
    fixed_module,
    fixed_source,
    function_source,
    knar_fix,
    original_module,
    run,
    shaped_arguments,
)

EXPECTED = expect_cases()
CASES = fixable_cases()


def dispatch_calls(source):
    """The `{...}.get(...)()` calls in `source`."""
    return [
        node
        for node in ast.walk(ast.parse(source))
        if isinstance(node, ast.Call)
        and isinstance(node.func, ast.Call)
        and isinstance(node.func.func, ast.Attribute)
        and node.func.func.attr == "get"
        and isinstance(node.func.func.value, ast.Dict)
    ]


@pytest.mark.parametrize("case", CASES, ids=lambda case: case.name)
@given(data=st.data())
def test_the_dispatch_does_what_the_chain_did_on_generated_inputs(case, data):
    args = data.draw(arguments_for(case))

    before = run(original_module(), case.name, args)
    after = run(fixed_module(), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", CASES, ids=lambda case: case.name)
def test_the_dispatch_does_what_the_chain_did_for_every_literal_its_chains_compare(case):
    literals = chain_values(case)
    assert literals, f"{case.name}: no literal found in its chains, so no arm would be reached"

    for leaves in product(literals, repeat=len(case.params)):
        args = shaped_arguments(case, *leaves)

        before = run(original_module(), case.name, args)
        after = run(fixed_module(), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"


@pytest.mark.parametrize("case", EXPECTED, ids=lambda case: case.name)
def test_every_expected_chain_is_rewritten_into_a_dict_dispatch(case):
    text = function_source(fixed_source(), case.name)

    # No `match` can be in it: the whole function parses as Python 3.8.
    ast.parse(text, feature_version=(3, 8))
    assert len(dispatch_calls(text)) >= len(case.chain_lines), text
    assert ".get(" in text
    assert text != function_source(shared.fixture_text(RULE), case.name)


def test_every_fixed_output_parses_as_python_3_8():
    text = fixed_source()

    ast.parse(text, feature_version=(3, 8))
    compile(text, "<fixed>", "exec")


def test_a_second_fix_changes_nothing():
    fixed = fixed_source()

    assert knar_fix(fixed, unsafe=True) == fixed


def test_the_plain_fix_does_not_apply_the_dispatch():
    # The dispatch is Unsafe: only `--unsafe-fixes` writes it.
    assert shared.fixed_source(RULE, unsafe=False) == shared.fixture_text(RULE)


def test_the_differential_test_has_functions_to_run():
    assert CASES
