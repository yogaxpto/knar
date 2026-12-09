"""KNR001 must leave a chain alone when a mechanical `match` would behave differently.

For each behaviour bail-out the naive conversion is shown to differ from the chain on a concrete
input (found by hypothesis, plus an explicit example), and knar is shown to keep the function as
it is in the fixture.
"""

import ast

import pytest
from hypothesis import find, settings
from knr001_harness import (
    FIXTURE,
    arguments_for,
    case_for,
    eq_int,
    eq_str,
    fixed_source,
    naive_function,
    original_module,
    run,
    run_function,
)

FIND_SETTINGS = settings(max_examples=3000, derandomize=True, database=None)


class OnlyEqualsTrue:
    """Equal to `True` and to nothing else: `x == True` holds, `case True:` (an `is` test) and
    `case 1:` do not."""

    def __eq__(self, other):
        return other is True

    __hash__ = None


class OnlyEqualsMinusTwoAndAHalf(int):
    """An int that answers `== -2.5` itself. `-2.5 == x` asks `float.__eq__` first, which answers
    for an int subclass (False); `case -2.5:` runs `x == -2.5`, which reaches this `__eq__`."""

    def __eq__(self, other):
        return other == -2.5

    __hash__ = None


# Bail-outs where hypothesis can find a differing input from the recipes of the harness. The two
# missing from the list need a subject whose `__eq__` the recipes cannot express: the arms before
# the compared value would catch every eq_int / eq_str (see the witness classes above).
FOUND_BY_HYPOTHESIS = [
    "bare_name_value_in_the_last_arm",
    "equals_singletons",
    "equals_none_flipped",
    "singletons_in_membership",
    "in_set",
]

# (function, one input on which the naive `match` differs from the chain, built lazily because the
# recipes come from the harness).
EXPLICIT_EXAMPLES = {
    # `case OTHER:` captures every value, the chain answers None for 5.
    "bare_name_value_in_the_last_arm": lambda: (5,),
    # `1 == True`, but `case True:` is an identity test.
    "equals_singletons": lambda: (1,),
    # `status == None` is answered by the str subclass, `case None:` never asks it.
    "equals_none_flipped": lambda: (eq_str("x", "always", True),),
    # Only `x == True` holds; the arms `== 1` and `== 2` before it do not.
    "equals_true_in_the_last_arm": lambda: (OnlyEqualsTrue(),),
    # `0 in {3, False}` by equality, `case 3 | False:` compares `0 is False`.
    "singletons_in_membership": lambda: (0,),
    # An unhashable subject raises in `in {1, 2}`, `case 1 | 2:` only compares.
    "in_set": lambda: (eq_int(1, "always", False),),
    # `-2.5 == x` is answered by float.__eq__, `case -2.5:` by the subclass.
    "flipped_comparisons": lambda: (OnlyEqualsMinusTwoAndAHalf(0),),
}
# `equals_singletons` has one arm per singleton, one input each.
EQUALS_SINGLETONS_EXAMPLES = {
    "one_equals_true": lambda: (1,),
    "zero_equals_false": lambda: (0,),
    "a_str_subclass_equal_to_everything_equals_none": lambda: (eq_str("x", "always", True),),
}

ALL_BAIL_OUTS = [*EXPLICIT_EXAMPLES, "bare_name_value"]


def function_source(text, name):
    for node in ast.parse(text).body:
        if isinstance(node, ast.FunctionDef) and node.name == name:
            return ast.get_source_segment(text, node)
    raise AssertionError(f"{name} is not defined")


def chain_and_naive_outcomes(name, args):
    chain = run(original_module(), name, args)
    naive = run_function(naive_function(name), original_module(), args)
    return chain, naive


@pytest.mark.parametrize("name", FOUND_BY_HYPOTHESIS)
def test_a_mechanical_match_answers_differently_from_the_chain_on_some_generated_input(name):
    def naive_differs(args):
        chain, naive = chain_and_naive_outcomes(name, args)
        return chain != naive

    args = find(arguments_for(case_for(name)), naive_differs, settings=FIND_SETTINGS)

    chain, naive = chain_and_naive_outcomes(name, args)
    assert chain != naive


@pytest.mark.parametrize("name", EXPLICIT_EXAMPLES)
def test_a_mechanical_match_answers_differently_from_the_chain_on_the_known_input(name):
    chain, naive = chain_and_naive_outcomes(name, EXPLICIT_EXAMPLES[name]())

    assert naive != chain


@pytest.mark.parametrize("example", EQUALS_SINGLETONS_EXAMPLES)
def test_a_mechanical_match_of_equals_singletons_answers_differently_for_each_singleton(example):
    args = EQUALS_SINGLETONS_EXAMPLES[example]()

    chain, naive = chain_and_naive_outcomes("equals_singletons", args)

    assert naive != chain


def test_a_mechanical_match_of_a_bare_name_value_is_not_even_valid_python():
    with pytest.raises(SyntaxError):
        naive_function("bare_name_value")


@pytest.mark.parametrize("name", ALL_BAIL_OUTS)
def test_knar_leaves_a_function_with_a_behaviour_bail_out_exactly_as_it_was(name):
    before = function_source(FIXTURE.read_text(encoding="utf-8"), name)

    after = function_source(fixed_source(), name)

    assert after == before
