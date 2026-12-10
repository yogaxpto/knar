"""With `min-branches = 2`, KNR001 reports and fixes two-arm chains, and the fix keeps the behaviour.

`KNR001_two_arms.py` is linted with `--target-version py310` under a `knar.toml` holding
`[rules.if-chain-to-match] min-branches = 2`. Every chain marked `# expect: KNR001` must get a
diagnostic with a safe fix, every chain marked `# ok:` none, and every fixed function must do what
the original did on generated inputs and on every literal its chains compare.
"""

import ast
from itertools import product

import differential_harness as shared
import pytest
from hypothesis import given
from hypothesis import strategies as st
from knr001_two_arms_harness import MATCH_RULE as RULE
from knr001_two_arms_harness import arguments_for, chain_values, without_config

EXPECTED = shared.expect_cases(RULE)
EXPECT_LINES = frozenset(line for case in EXPECTED for line in case.chain_lines)


def function_source(text, name):
    return ast.get_source_segment(text, shared.function_nodes(text, RULE.methods)[name])


def assert_fixed(case):
    assert case in shared.fixable_cases(RULE), (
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


def test_every_chain_marked_expect_has_a_safe_fix():
    assert EXPECT_LINES - shared.fix_lines(RULE, "safe") == frozenset()


def test_no_chain_marked_ok_is_reported():
    assert shared.ok_chain_lines(RULE) & shared.diagnostic_lines(RULE) == frozenset()


def test_every_diagnostic_is_a_chain_marked_expect():
    assert shared.diagnostic_lines(RULE) - EXPECT_LINES == frozenset()


@pytest.mark.parametrize("case", EXPECTED, ids=lambda case: case.name)
def test_the_fix_rewrites_every_chain_marked_expect_into_a_match(case):
    text = function_source(shared.fixed_source(RULE), case.name)
    matches = [node for node in ast.walk(ast.parse(text)) if isinstance(node, ast.Match)]

    assert len(matches) == len(case.chain_lines), text


def test_the_fix_leaves_every_function_without_a_chain_marked_expect_unchanged():
    original, fixed = shared.fixture_text(RULE), shared.fixed_source(RULE)
    expected = {case.name for case in EXPECTED}

    changed = [
        name
        for name in shared.functions(RULE)
        if name not in expected and function_source(original, name) != function_source(fixed, name)
    ]

    assert changed == []


def test_a_second_fix_changes_nothing():
    fixed = shared.fixed_source(RULE)
    copy = shared.write_copy(RULE, "refix", fixed)

    shared.fix_file(RULE, copy)

    assert copy.read_text(encoding="utf-8") == fixed


@pytest.mark.parametrize("case", EXPECTED, ids=lambda case: case.name)
@given(data=st.data())
def test_the_fixed_function_does_what_the_original_did_on_generated_inputs(case, data):
    assert_fixed(case)
    args = data.draw(arguments_for(RULE, case))

    before = shared.run(shared.original_module(RULE), case.name, args)
    after = shared.run(shared.fixed_module(RULE), case.name, args)

    assert after == before


@pytest.mark.parametrize("case", EXPECTED, ids=lambda case: case.name)
def test_the_fixed_function_does_what_the_original_did_for_every_literal_its_chains_compare(case):
    assert_fixed(case)
    literals = chain_values(RULE, case)
    assert literals, f"{case.name}: no literal found in its chains, so no arm would be reached"

    for leaves in product(literals, repeat=len(case.params)):
        args = shared.shaped_arguments(RULE, case, *leaves)

        before = shared.run(shared.original_module(RULE), case.name, args)
        after = shared.run(shared.fixed_module(RULE), case.name, args)

        assert after == before, f"{case.name}{leaves!r}"
