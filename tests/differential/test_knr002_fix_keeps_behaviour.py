"""KNR002's fix must not change what a fixture function does.

Every function (or method) whose chain knar rewrites is run before and after the fix on generated
inputs and on an instance of every class its chains check; the return value, the exception and the
side effects must be identical. The Safe fix is run with `--fix`; the Unsafe one with
`--unsafe-fixes`, minus the two functions whose Unsafe fix changes behaviour by design (see
`test_knr002_bail_outs`).
"""

from itertools import product

import pytest
from hypothesis import given
from hypothesis import strategies as st
from knr002_harness import (
    arguments_for,
    chain_instances,
    fixable_cases,
    fixed_module,
    original_module,
    run,
    shaped_arguments,
)
from test_knr002_bail_outs import UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR

SAFE_CASES = fixable_cases()
UNSAFE_CASES = [
    case
    for case in fixable_cases(unsafe=True)
    if case.name not in UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR
]


@pytest.mark.parametrize("case", SAFE_CASES, ids=lambda case: case.name)
@given(data=st.data())
def test_the_fixed_function_does_what_the_original_did_on_generated_inputs(case, data):
    args = data.draw(arguments_for(case))

    before = run(original_module(), case.name, args)
    after = run(fixed_module(), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", SAFE_CASES, ids=lambda case: case.name)
def test_the_fixed_function_does_what_the_original_did_for_every_instance_its_chains_check(case):
    instances = chain_instances(case)
    assert instances, f"{case.name}: no instance of a class its chains check"

    for leaves in product(instances, repeat=len(case.params)):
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
def test_the_unsafe_fixed_function_does_what_the_original_did_for_every_instance_its_chains_check(
    case,
):
    instances = chain_instances(case)
    assert instances, f"{case.name}: no instance of a class its chains check"

    for leaves in product(instances, repeat=len(case.params)):
        args = shaped_arguments(case, *leaves)

        before = run(original_module(), case.name, args)
        after = run(fixed_module(unsafe=True), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"
