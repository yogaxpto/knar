"""KNR001 reports and fixes a chain whose first arms fit a `match` and whose later arm does not.

On a 3.10+ target a chain whose first k arms fit (k >= 1, k + 1 >= `min-branches`) and whose arm
k + 1 does not is rewritten into `case` arms for the prefix and a `case _:` holding the rest of the
chain verbatim (`elif` turned into `if`). The fixture's `partial_*` functions are each in a section
that names the fix they get; the fix must keep what the function does on generated inputs and on
every literal its chains compare, the remainder arms included.
"""

import ast
import re
from itertools import product

import differential_harness as shared
import partial_harness as partial
import pytest
from hypothesis import given
from hypothesis import strategies as st
from knr001_harness import (
    RULE,
    arguments_for,
    chain_values,
    diagnostic_lines,
    fixable_cases,
    fixed_module,
    fixed_source,
    original_module,
    run,
    safe_fix_lines,
    shaped_arguments,
    unsafe_fix_lines,
)
from knr001_two_arms_harness import MATCH_RULE

ALL = partial.cases_in(RULE)
SAFE = partial.cases_in(RULE, "safe")
UNSAFE = partial.cases_in(RULE, "unsafe")
LEFT_ALONE = partial.cases_in(RULE, "display-only-or-none")

# One predicate per kind of arm that ends the prefix, over the source of a `partial_*` function.
BOUNDARY_KINDS = {
    "== True": lambda source: "== True" in source,
    "== False": lambda source: "== False" in source,
    "== None": lambda source: "== None" in source or "None ==" in source,
    "a bare name": lambda source: bool(
        re.search(r"== (LIMIT|OTHER)\b|\bLIMIT ==|, LIMIT\)", source)
    ),
    "a set": lambda source: bool(re.search(r"\bin \{", source)),
    "a float": lambda source: bool(re.search(r"\b\d+\.\d+\b", source)),
    "a complex number": lambda source: bool(re.search(r"\b\d+j\b", source)),
    "is not": lambda source: "is not" in source,
    "another subject": lambda source: "OTHER == 20" in source,
}


def source_of(name):
    return ast.get_source_segment(shared.fixture_text(RULE), shared.functions(RULE)[name])


def test_the_fixture_has_partial_cases_in_every_section():
    assert ALL
    assert SAFE
    assert UNSAFE
    assert LEFT_ALONE
    assert len(ALL) == len(SAFE) + len(UNSAFE) + len(LEFT_ALONE)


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


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
def test_every_partial_case_of_the_safe_section_has_a_safe_fix(case):
    assert partial.rows(case) - safe_fix_lines() == frozenset()


@pytest.mark.parametrize("case", UNSAFE, ids=lambda case: case.name)
def test_a_partial_case_of_the_unsafe_section_has_an_unsafe_fix_that_fix_does_not_apply(case):
    assert partial.rows(case) - unsafe_fix_lines() == frozenset()
    assert partial.rows(case).isdisjoint(safe_fix_lines())
    assert case not in fixable_cases()


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
def test_the_fix_writes_the_prefix_as_case_arms_and_the_rest_verbatim_under_case_underscore(case):
    assert case in fixable_cases(), f"{case.name}: knar did not fix its partial chain"

    partial.assert_partial_chain(RULE, case, fixed_source(), min_branches=3)


@pytest.mark.parametrize("case", [*SAFE, *UNSAFE], ids=lambda case: case.name)
def test_the_unsafe_fix_writes_the_same_shape(case):
    assert case in fixable_cases(unsafe=True), f"{case.name}: knar did not fix its partial chain"

    partial.assert_partial_chain(RULE, case, fixed_source(unsafe=True), min_branches=3)


@pytest.mark.parametrize("case", LEFT_ALONE, ids=lambda case: case.name)
def test_a_partial_case_whose_text_cannot_be_moved_safely_gets_no_edit(case):
    assert partial.rows(case).isdisjoint(safe_fix_lines())
    assert case not in shared.fixable_cases(RULE)
    assert case not in shared.fixable_cases(RULE, unsafe=True)


@pytest.mark.parametrize("unsafe", [False, True], ids=["fix", "unsafe_fixes"])
def test_a_second_fix_changes_nothing(unsafe):
    fixed = shared.fixed_source(RULE, unsafe)
    copy = shared.write_copy(RULE, "refix", fixed)

    shared.fix_file(RULE, copy, unsafe)

    assert copy.read_text(encoding="utf-8") == fixed


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
@given(data=st.data())
def test_the_fixed_function_does_what_the_original_did_on_generated_inputs(case, data):
    assert case in fixable_cases(), f"{case.name}: knar did not fix its partial chain"
    args = data.draw(arguments_for(case))

    before = run(original_module(), case.name, args)
    after = run(fixed_module(), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
def test_the_fixed_function_does_what_the_original_did_for_every_literal_its_chains_compare(case):
    assert case in fixable_cases(), f"{case.name}: knar did not fix its partial chain"
    literals = chain_values(case)
    assert literals, f"{case.name}: no literal found in its chains, so no arm would be reached"

    for leaves in product(literals, repeat=len(case.params)):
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
def test_the_unsafe_fixed_function_does_what_the_original_did_for_every_literal_it_compares(case):
    assert case in fixable_cases(unsafe=True), f"{case.name}: knar did not fix its partial chain"
    literals = chain_values(case)
    assert literals, f"{case.name}: no literal found in its chains, so no arm would be reached"

    for leaves in product(literals, repeat=len(case.params)):
        args = shaped_arguments(case, *leaves)

        before = run(original_module(), case.name, args)
        after = run(fixed_module(unsafe=True), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"


@pytest.mark.parametrize("case", ALL, ids=lambda case: case.name)
def test_the_inputs_hold_every_module_constant_that_a_chain_compares(case):
    """A remainder arm such as `status == LIMIT` is reached only by the value of `LIMIT`."""
    module = vars(original_module())
    wanted = set()
    for node in ast.walk(shared.functions(RULE)[case.name]):
        if isinstance(node, ast.Compare):
            for operand in (node.left, *node.comparators):
                collection = isinstance(operand, ast.Tuple | ast.List | ast.Set)
                for element in operand.elts if collection else [operand]:
                    value = module.get(element.id) if isinstance(element, ast.Name) else None
                    if type(value) in (int, str):
                        wanted.add((type(value).__name__, repr(value)))
    have = {(type(value).__name__, repr(value)) for value in chain_values(case)}

    assert wanted - have == set()


# --- Two-arm chains, `min-branches = 2`: one `case` besides `case _:` ----------------------------

TWO_ARMS = partial.cases_in(MATCH_RULE)


def test_the_two_arm_fixture_has_a_partial_case():
    assert TWO_ARMS
    assert {case.name for case in TWO_ARMS} <= {c.name for c in shared.expect_cases(MATCH_RULE)}


@pytest.mark.parametrize("case", TWO_ARMS, ids=lambda case: case.name)
def test_a_two_arm_partial_case_is_reported_with_a_safe_fix(case):
    assert partial.rows(case) - shared.diagnostic_lines(MATCH_RULE) == frozenset()
    assert partial.rows(case) - shared.fix_lines(MATCH_RULE, "safe") == frozenset()


@pytest.mark.parametrize("case", TWO_ARMS, ids=lambda case: case.name)
def test_a_two_arm_partial_case_becomes_one_case_and_case_underscore(case):
    prefix = partial.assert_partial_chain(
        MATCH_RULE, case, shared.fixed_source(MATCH_RULE), min_branches=2
    )

    assert prefix == 1
