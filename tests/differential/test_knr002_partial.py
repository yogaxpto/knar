"""KNR002 reports and fixes a chain whose first arms are `isinstance` checks and a later arm is not.

On a 3.10+ target a chain whose first k arms fit (k >= 1, k + 1 >= `min-branches`) and whose arm
k + 1 does not is rewritten into `case` arms for the prefix and a `case _:` holding the rest of the
chain verbatim (`elif` turned into `if`). The fix has the applicability of the prefix: safe, unsafe
for a class that may not be one, display-only or none for text it cannot move. The fixture's
`partial_*` functions are each in a section that names the fix they get; a fixed one must do what
the original did on generated inputs and on an instance of every class its chains check, the
remainder arms included. Below 3.10 nothing is reported.
"""

import ast
import dataclasses
import re
from itertools import product

import differential_harness as shared
import partial_harness as partial
import pytest
from hypothesis import given
from hypothesis import strategies as st
from knr002_harness import (
    RULE,
    arguments_for,
    chain_constants,
    chain_instances,
    diagnostic_lines,
    fix_lines,
    fixable_cases,
    fixed_module,
    fixed_source,
    original_module,
    run,
    shaped_arguments,
)
from knr002_two_arms_harness import RULE as TWO_ARMS_RULE

ALL = partial.cases_in(RULE)
SAFE = partial.cases_in(RULE, "safe")
UNSAFE = partial.cases_in(RULE, "unsafe")
DISPLAY_ONLY = partial.cases_in(RULE, "display-only")
NO_FIX = partial.cases_in(RULE, "none")

# One predicate per kind of arm that ends the prefix, over the source of a `partial_*` function.
BOUNDARY_KINDS = {
    "a comparison arm (`==`)": lambda source: bool(re.search(r"\bvalue == ", source)),
    "a comparison arm (`is None`)": lambda source: "value is None" in source,
    "a comparison arm (`in`)": lambda source: bool(re.search(r"\bvalue in \(", source)),
    "`not isinstance`": lambda source: "not isinstance(" in source,
    "a keyword argument": lambda source: "classinfo=" in source,
    "a union": lambda source: bool(re.search(r"isinstance\(value, \w+ \| \w+\)", source)),
    "one argument": lambda source: "isinstance(value)" in source,
    "three arguments": lambda source: bool(re.search(r"isinstance\(value, \w+, \w+\)", source)),
    "an `and` / `or` with a condition": lambda source: bool(
        re.search(r"isinstance\(value, float\) (and|or) value", source)
    ),
    "another subject": lambda source: "isinstance(other, " in source,
}

BELOW_310 = dataclasses.replace(
    RULE, knar_args=("--target-version", "py39"), module_prefix="knr002_partial_py39"
)


def source_of(name):
    return ast.get_source_segment(shared.fixture_text(RULE), shared.functions(RULE)[name])


def test_the_fixture_has_partial_cases_in_every_section():
    assert SAFE
    assert UNSAFE
    assert DISPLAY_ONLY
    assert NO_FIX
    assert len(ALL) == len(SAFE) + len(UNSAFE) + len(DISPLAY_ONLY) + len(NO_FIX)


def test_the_partial_chain_on_an_attribute_subject_is_in_the_unsafe_section_not_the_safe_one():
    assert "partial_attribute_subject" in {case.name for case in UNSAFE}
    assert "partial_attribute_subject" not in {case.name for case in SAFE}


def test_every_partial_case_is_marked_expect():
    expected = {case.name for case in shared.expect_cases(RULE)}

    assert {case.name for case in ALL} - expected == set()


@pytest.mark.parametrize("kind", BOUNDARY_KINDS)
def test_the_fixture_has_a_partial_case_for_every_kind_of_arm_that_ends_the_prefix(kind):
    matching = [case.name for case in ALL if BOUNDARY_KINDS[kind](source_of(case.name))]

    assert matching, f"no partial case with {kind}"


@pytest.mark.parametrize("case", ALL, ids=lambda case: case.name)
def test_every_partial_case_is_reported(case):
    assert partial.rows(case) - diagnostic_lines() == frozenset()


@pytest.mark.parametrize("case", ALL, ids=lambda case: case.name)
def test_no_partial_case_is_reported_below_python_3_10(case):
    assert partial.rows(case) & shared.diagnostic_lines(BELOW_310) == frozenset()


# --- Applicability: the one of the prefix --------------------------------------------------------


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
def test_a_partial_case_of_the_safe_section_has_a_safe_fix(case):
    assert partial.rows(case) - fix_lines("safe") == frozenset()


@pytest.mark.parametrize("case", UNSAFE, ids=lambda case: case.name)
def test_a_partial_case_of_the_unsafe_section_has_an_unsafe_fix_that_fix_does_not_apply(case):
    assert partial.rows(case) - fix_lines("unsafe") == frozenset()
    assert partial.rows(case).isdisjoint(fix_lines("safe"))
    assert case not in fixable_cases()


@pytest.mark.parametrize("case", DISPLAY_ONLY, ids=lambda case: case.name)
def test_a_partial_case_of_the_display_only_section_has_a_display_only_fix(case):
    assert partial.rows(case) - fix_lines("display-only") == frozenset()
    assert case not in fixable_cases()
    assert case not in fixable_cases(unsafe=True)


@pytest.mark.parametrize("case", NO_FIX, ids=lambda case: case.name)
def test_a_partial_case_of_the_no_fix_section_has_no_fix(case):
    with_a_fix = fix_lines("safe") | fix_lines("unsafe") | fix_lines("display-only")

    assert partial.rows(case).isdisjoint(with_a_fix)
    assert case not in fixable_cases()
    assert case not in fixable_cases(unsafe=True)


# --- The shape of the fixed chain ----------------------------------------------------------------


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
def test_the_fix_writes_the_prefix_as_case_arms_and_the_rest_verbatim_under_case_underscore(case):
    assert case in fixable_cases(), f"{case.name}: knar did not fix its partial chain"

    partial.assert_partial_chain(RULE, case, fixed_source(), min_branches=3)


@pytest.mark.parametrize("case", [*SAFE, *UNSAFE], ids=lambda case: case.name)
def test_the_unsafe_fix_writes_the_same_shape(case):
    assert case in fixable_cases(unsafe=True), f"{case.name}: knar did not fix its partial chain"

    partial.assert_partial_chain(RULE, case, fixed_source(unsafe=True), min_branches=3)


@pytest.mark.parametrize("unsafe", [False, True], ids=["fix", "unsafe_fixes"])
def test_a_second_fix_changes_nothing(unsafe):
    fixed = shared.fixed_source(RULE, unsafe)
    copy = shared.write_copy(RULE, "refix", fixed)

    shared.fix_file(RULE, copy, unsafe)

    assert copy.read_text(encoding="utf-8") == fixed


# --- Behaviour -----------------------------------------------------------------------------------


def instances_of(case):
    return [*chain_instances(case), *chain_constants(case)]


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
@given(data=st.data())
def test_the_fixed_function_does_what_the_original_did_on_generated_inputs(case, data):
    assert case in fixable_cases(), f"{case.name}: knar did not fix its partial chain"
    args = data.draw(arguments_for(case))

    before = run(original_module(), case.name, args)
    after = run(fixed_module(), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
def test_the_fixed_function_does_what_the_original_did_for_every_instance_its_chains_check(case):
    assert case in fixable_cases(), f"{case.name}: knar did not fix its partial chain"
    instances = instances_of(case)
    assert instances, f"{case.name}: no instance of a class its chains check"

    for leaves in product(instances, repeat=len(case.params)):
        args = shaped_arguments(case, *leaves)

        before = run(original_module(), case.name, args)
        after = run(fixed_module(), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"


@pytest.mark.parametrize("case", [*SAFE, *UNSAFE], ids=lambda case: case.name)
@given(data=st.data())
def test_the_unsafe_fixed_function_does_what_the_original_did_on_generated_inputs(case, data):
    assert case in fixable_cases(unsafe=True), f"{case.name}: knar did not fix its partial chain"
    args = data.draw(arguments_for(case))

    before = run(original_module(), case.name, args)
    after = run(fixed_module(unsafe=True), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", [*SAFE, *UNSAFE], ids=lambda case: case.name)
def test_the_unsafe_fixed_function_does_what_the_original_did_for_every_instance_it_checks(case):
    assert case in fixable_cases(unsafe=True), f"{case.name}: knar did not fix its partial chain"
    instances = instances_of(case)
    assert instances, f"{case.name}: no instance of a class its chains check"

    for leaves in product(instances, repeat=len(case.params)):
        args = shaped_arguments(case, *leaves)

        before = run(original_module(), case.name, args)
        after = run(fixed_module(unsafe=True), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"


@pytest.mark.parametrize("case", ALL, ids=lambda case: case.name)
def test_the_inputs_reach_the_last_arm_of_every_chain(case):
    """The remainder is where a partial chain differs from a plain one: some input must get to its
    last arm (the `else`, or the last `elif`) and make it return."""
    function = shared.functions(RULE)[case.name]
    head = next(
        node
        for node in ast.walk(function)
        if isinstance(node, ast.If) and node.lineno == case.chain_lines[0]
    )
    last = shared.chain_nodes(head, shared.fixture_lines(RULE))[-1]
    final = last.orelse or last.body
    returns = [
        node.value.value
        for statement in final
        for node in ast.walk(statement)
        if isinstance(node, ast.Return) and isinstance(node.value, ast.Constant)
    ]
    if not returns:
        pytest.skip("the last arm does not return a constant")

    returned, raised = set(), set()
    for leaves in product([*instances_of(case), object()], repeat=len(case.params)):
        outcome = run(original_module(), case.name, shaped_arguments(case, *leaves))
        returned.add(outcome.returned)
        raised.add(outcome.raised and outcome.raised[0])

    # A last arm that calls `isinstance` with a keyword or the wrong number of arguments raises.
    assert repr(returns[0]) in returned or "TypeError" in raised


# --- Two-arm chains, `min-branches = 2`: one `case` besides `case _:` ----------------------------

TWO_ARMS = partial.cases_in(TWO_ARMS_RULE)


def test_the_two_arm_fixture_has_partial_cases():
    assert TWO_ARMS
    assert {case.name for case in TWO_ARMS} <= {c.name for c in shared.expect_cases(TWO_ARMS_RULE)}


@pytest.mark.parametrize("case", TWO_ARMS, ids=lambda case: case.name)
def test_a_two_arm_partial_case_is_reported_with_a_safe_fix(case):
    assert partial.rows(case) - shared.diagnostic_lines(TWO_ARMS_RULE) == frozenset()
    assert partial.rows(case) - shared.fix_lines(TWO_ARMS_RULE, "safe") == frozenset()


@pytest.mark.parametrize("case", TWO_ARMS, ids=lambda case: case.name)
def test_a_two_arm_partial_case_becomes_one_case_and_case_underscore(case):
    prefix = partial.assert_partial_chain(
        TWO_ARMS_RULE, case, shared.fixed_source(TWO_ARMS_RULE), min_branches=2
    )

    assert prefix == 1
