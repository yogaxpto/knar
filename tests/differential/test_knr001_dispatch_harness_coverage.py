"""The dispatch differential test must cover what knar fixes on Python 3.8 and 3.9.

Everything is derived from the fixture and from knar's own json output, never from a list of names
written by hand.
"""

import importlib
import json
import re

import differential_harness as shared
from knar_cli import run_knar
from knr001_dispatch_harness import (
    FIXTURE,
    RULE,
    diagnostic_lines,
    diagnostics,
    expect_cases,
    fix_lines,
    fixable_cases,
)

DISPATCH_MESSAGE = re.compile(r"^Convert `if`/`elif` chain on `[^`]+` to a dict dispatch$")
# On 3.10 and later a duplicate value adds "; `1` is compared more than once".
MATCH_MESSAGE = re.compile(
    r"^Convert `if`/`elif` chain on `[^`]+` to `match`(; `[^`]+` is compared more than once)?$"
)


def knar_json(version):
    """The KNR001 diagnostics of `knar check --output-format json --target-version <version>` on a
    copy of the dispatch fixture."""
    copy = shared.write_copy(RULE, f"target-{version}")
    result = run_knar(
        "check",
        "--output-format",
        "json",
        "--target-version",
        version,
        copy.name,
        cwd=copy.parent,
    )
    assert result.returncode in (0, 1), result.stderr
    return [d for d in json.loads(result.stdout) if d["code"] == "KNR001"]


def test_the_fixture_has_chains_that_knar_reports():
    assert FIXTURE.is_file()
    assert expect_cases()


def test_every_function_knar_fixes_with_an_unsafe_fix_is_in_the_differential_test():
    expected = {
        case.name for case in expect_cases() if fix_lines("unsafe").intersection(case.chain_lines)
    }

    assert {case.name for case in fixable_cases()} == expected
    assert expected


def test_every_expected_chain_has_an_unsafe_fix_and_none_a_safe_one():
    marked = {line for case in expect_cases() for line in case.chain_lines}

    assert fix_lines("unsafe") == marked
    assert fix_lines("safe") == frozenset()


def test_every_reported_chain_line_of_the_fixture_is_a_diagnostic_of_knar_on_py39():
    marked = {line for case in expect_cases() for line in case.chain_lines}

    assert marked - diagnostic_lines() == set()


def test_every_diagnostic_of_knar_on_py39_is_a_chain_marked_expect():
    marked = {line for case in expect_cases() for line in case.chain_lines}

    assert diagnostic_lines() - marked == set()


def test_the_messages_on_py39_name_the_dict_dispatch():
    found = diagnostics()

    assert found
    assert [d["message"] for d in found if not DISPATCH_MESSAGE.match(d["message"])] == []


def test_the_differential_test_is_parametrised_over_exactly_the_fixable_cases():
    module = importlib.import_module("test_knr001_dispatch_keeps_behaviour")
    cases_run = []
    for test in (
        module.test_the_dispatch_does_what_the_chain_did_on_generated_inputs,
        module.test_the_dispatch_does_what_the_chain_did_for_every_literal_its_chains_compare,
    ):
        marks = [mark for mark in test.pytestmark if mark.name == "parametrize"]
        assert len(marks) == 1
        cases_run.append(list(marks[0].args[1]))

    assert cases_run == [fixable_cases(), fixable_cases()]


def test_py310_on_the_dispatch_fixture_reports_match_chains_not_dispatches():
    found = knar_json("py310")

    assert found
    assert [d["message"] for d in found if not MATCH_MESSAGE.match(d["message"])] == []


def test_py37_reports_no_knr001():
    assert knar_json("py37") == []
