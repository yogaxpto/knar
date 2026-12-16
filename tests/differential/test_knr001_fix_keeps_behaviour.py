"""KNR001's fix must not change what a fixture function does.

Every function whose chain knar rewrites is run before and after the fix on generated inputs and
on every literal its chains compare; the return value, the exception and the calls made must be
identical. The Safe fix is run with `--fix`; the Unsafe one (the chains on an attribute subject)
with `--unsafe-fixes`, on plain `SimpleNamespace` inputs, whose attributes are plain values.
"""

from itertools import product

import pytest
from hypothesis import given
from hypothesis import strategies as st
from knr001_harness import (
    arguments_for,
    chain_values,
    fixable_cases,
    fixed_module,
    original_module,
    run,
    shaped_arguments,
)

CASES = fixable_cases()
UNSAFE_CASES = fixable_cases(unsafe=True)


@pytest.mark.parametrize("case", CASES, ids=lambda case: case.name)
@given(data=st.data())
def test_the_fixed_function_does_what_the_original_did_on_generated_inputs(case, data):
    args = data.draw(arguments_for(case))

    before = run(original_module(), case.name, args)
    after = run(fixed_module(), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", CASES, ids=lambda case: case.name)
def test_the_fixed_function_does_what_the_original_did_for_every_literal_its_chains_compare(case):
    literals = chain_values(case)
    assert literals, f"{case.name}: no literal found in its chains, so no arm would be reached"

    for leaves in product(literals, repeat=len(case.params)):
        args = shaped_arguments(case, *leaves)

        before = run(original_module(), case.name, args)
        after = run(fixed_module(), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"


@pytest.mark.parametrize("case", UNSAFE_CASES, ids=lambda case: case.name)
@given(data=st.data())
def test_the_unsafe_fixed_function_does_what_the_original_did_on_generated_inputs(case, data):
    args = data.draw(arguments_for(case))

    before = run(original_module(), case.name, args)
    after = run(fixed_module(unsafe=True), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", UNSAFE_CASES, ids=lambda case: case.name)
def test_the_unsafe_fixed_function_does_what_the_original_did_for_every_literal_its_chains_compare(
    case,
):
    literals = chain_values(case)
    assert literals, f"{case.name}: no literal found in its chains, so no arm would be reached"

    for leaves in product(literals, repeat=len(case.params)):
        args = shaped_arguments(case, *leaves)

        before = run(original_module(), case.name, args)
        after = run(fixed_module(unsafe=True), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"
