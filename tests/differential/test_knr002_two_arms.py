"""With `min-branches = 2`, KNR002 reports and fixes two-arm chains, and the fix keeps the behaviour.

`KNR002_two_arms.py` is linted with `--target-version py310` under a `knar.toml` holding
`[rules.isinstance-chain-to-match] min-branches = 2`. Every chain marked `# expect: KNR002` must get
a diagnostic with a safe fix, every chain marked `# ok:` none, and every fixed function (or method)
must do what the original did on generated inputs and on an instance of every class its chains
check: the return value, the exception, `CALLS` and the harness side-effect log.

A chain on an attribute (`if_and_else_attribute_subject`) has an Unsafe fix that plain `--fix` does
not apply; it is checked for the same behaviour under `--fix --unsafe-fixes`. Every other chain has a
Safe fix.
"""

import ast
from itertools import product

import differential_harness as shared
import pytest
from hypothesis import given
from hypothesis import strategies as st
from knr002_harness import run
from knr002_two_arms_harness import (
    RULE,
    arguments_for,
    chain_constants,
    chain_instances,
    without_config,
)

EXPECTED = shared.expect_cases(RULE)
EXPECT_LINES = frozenset(line for case in EXPECTED for line in case.chain_lines)
# The chains whose subject is an attribute of a parameter: their fix is Unsafe.
UNSAFE_NAMES = ["if_and_else_attribute_subject"]
UNSAFE = [case for case in EXPECTED if case.name in UNSAFE_NAMES]
SAFE = [case for case in EXPECTED if case.name not in UNSAFE_NAMES]


def function_source(text, name):
    return ast.get_source_segment(text, shared.function_nodes(text, RULE.methods)[name])


def assert_fixed(case, unsafe=False):
    assert case in shared.fixable_cases(RULE, unsafe), (
        f"{case.name}: knar did not fix its two-arm chain with `min-branches = 2`"
    )


def test_the_fixture_has_reported_and_not_reported_chains():
    assert EXPECTED
    assert shared.ok_chain_lines(RULE)


def test_every_chain_marked_expect_has_two_arms():
    arms = {line: shared.chain_arm_count(RULE, line) for line in EXPECT_LINES}

    assert {line: count for line, count in arms.items() if count != 2} == {}


def test_without_the_config_no_two_arm_chain_is_reported():
    assert shared.diagnostic_lines(without_config(RULE)) == frozenset()


def test_every_chain_marked_expect_is_reported():
    assert EXPECT_LINES - shared.diagnostic_lines(RULE) == frozenset()


def test_the_fixture_has_safe_and_unsafe_chains():
    assert SAFE
    assert [case.name for case in UNSAFE] == UNSAFE_NAMES


def test_every_chain_marked_expect_has_a_safe_or_an_unsafe_fix():
    fixed = shared.fix_lines(RULE, "safe") | shared.fix_lines(RULE, "unsafe")

    assert EXPECT_LINES - fixed == frozenset()


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
def test_a_chain_on_a_name_has_a_safe_fix(case):
    assert frozenset(case.chain_lines) - shared.fix_lines(RULE, "safe") == frozenset()


@pytest.mark.parametrize("case", UNSAFE, ids=lambda case: case.name)
def test_a_chain_on_an_attribute_has_an_unsafe_fix_that_fix_does_not_apply(case):
    rows = frozenset(case.chain_lines)

    assert rows - shared.fix_lines(RULE, "unsafe") == frozenset()
    assert rows.isdisjoint(shared.fix_lines(RULE, "safe"))
    assert case not in shared.fixable_cases(RULE)
    assert case in shared.fixable_cases(RULE, unsafe=True)


def test_no_chain_marked_ok_is_reported():
    assert shared.ok_chain_lines(RULE) & shared.diagnostic_lines(RULE) == frozenset()


def test_every_diagnostic_is_a_chain_marked_expect():
    assert shared.diagnostic_lines(RULE) - EXPECT_LINES == frozenset()


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
def test_the_fix_rewrites_every_chain_marked_expect_into_a_match(case):
    text = function_source(shared.fixed_source(RULE), case.name)
    matches = [node for node in ast.walk(ast.parse(text)) if isinstance(node, ast.Match)]

    assert len(matches) == len(case.chain_lines), text


@pytest.mark.parametrize("case", EXPECTED, ids=lambda case: case.name)
def test_the_unsafe_fix_rewrites_every_chain_marked_expect_into_a_match(case):
    text = function_source(shared.fixed_source(RULE, unsafe=True), case.name)
    matches = [node for node in ast.walk(ast.parse(text)) if isinstance(node, ast.Match)]

    assert len(matches) == len(case.chain_lines), text


def test_the_fix_leaves_every_function_without_a_chain_marked_expect_unchanged():
    original, fixed = shared.fixture_text(RULE), shared.fixed_source(RULE)
    expected = {case.name for case in SAFE}

    changed = [
        name
        for name in shared.functions(RULE)
        if name not in expected and function_source(original, name) != function_source(fixed, name)
    ]

    assert changed == []


@pytest.mark.parametrize("unsafe", [False, True], ids=["fix", "unsafe_fixes"])
def test_a_second_fix_changes_nothing(unsafe):
    fixed = shared.fixed_source(RULE, unsafe)
    copy = shared.write_copy(RULE, "refix", fixed)

    shared.fix_file(RULE, copy, unsafe)

    assert copy.read_text(encoding="utf-8") == fixed


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
@given(data=st.data())
def test_the_fixed_function_does_what_the_original_did_on_generated_inputs(case, data):
    assert_fixed(case)
    args = data.draw(arguments_for(case))

    before = run(shared.original_module(RULE), case.name, args)
    after = run(shared.fixed_module(RULE), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", SAFE, ids=lambda case: case.name)
def test_the_fixed_function_does_what_the_original_did_for_every_instance_its_chains_check(case):
    assert_fixed(case)
    instances = [*chain_instances(case), *chain_constants(case)]
    assert instances, f"{case.name}: no instance of a class its chains check"

    for leaves in product(instances, repeat=len(case.params)):
        args = shared.shaped_arguments(RULE, case, *leaves)

        before = run(shared.original_module(RULE), case.name, args)
        after = run(shared.fixed_module(RULE), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"


@pytest.mark.parametrize("case", EXPECTED, ids=lambda case: case.name)
@given(data=st.data())
def test_the_unsafe_fixed_function_does_what_the_original_did_on_generated_inputs(case, data):
    assert_fixed(case, unsafe=True)
    args = data.draw(arguments_for(case))

    before = run(shared.original_module(RULE), case.name, args)
    after = run(shared.fixed_module(RULE, unsafe=True), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", EXPECTED, ids=lambda case: case.name)
def test_the_unsafe_fixed_function_does_what_the_original_did_for_every_instance_its_chains_check(
    case,
):
    assert_fixed(case, unsafe=True)
    instances = [*chain_instances(case), *chain_constants(case)]
    assert instances, f"{case.name}: no instance of a class its chains check"

    for leaves in product(instances, repeat=len(case.params)):
        args = shared.shaped_arguments(RULE, case, *leaves)

        before = run(shared.original_module(RULE), case.name, args)
        after = run(shared.fixed_module(RULE, unsafe=True), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"
