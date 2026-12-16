"""The differential harness must cover what knar fixes, and must be able to see a difference.

Everything here is derived from the fixture and from knar's own json output, never from a list
of names written by hand.
"""

import ast
import importlib
import io
import math
import types

import differential_harness as shared
import pytest
from hypothesis import find, settings
from knr001_harness import (
    FIXTURE,
    EnumRef,
    _fixture_lines,
    arguments_for,
    case_for,
    diagnostic_lines,
    expect_cases,
    fixable_cases,
    fixed_module,
    materialise,
    original_module,
    run,
    run_function,
    safe_fix_lines,
    unsafe_fix_lines,
    values,
)

FIND_SETTINGS = settings(max_examples=3000, derandomize=True, database=None)

# A chain on an attribute of a parameter or of a `from`-imported name or a two-level chain: Unsafe.
ATTRIBUTE_SUBJECT_CASES = [
    "attribute_subject",
    "deep_attribute_subject",
    "partial_attribute_subject",
    "from_import_attribute_subject",
    "nested_module_attribute_subject",
]
# `M.a` with `M` bound only by `import`: Safe, and a case without parameters.
MODULE_ATTRIBUTE_CASES = ["module_attribute_subject", "aliased_module_attribute_subject"]


def is_exact(value, kind):
    return type(value) is kind


def is_eq_subclass(value, base, hashable):
    return (
        isinstance(value, base)
        and type(value) not in (base, bool)
        and (type(value).__hash__ is not None) == hashable
    )


REQUIRED_KINDS = {
    "an int": lambda v: is_exact(v, int),
    "a bool": lambda v: is_exact(v, bool),
    "a finite float": lambda v: is_exact(v, float) and math.isfinite(v),
    "nan": lambda v: is_exact(v, float) and math.isnan(v),
    "negative zero": lambda v: is_exact(v, float) and v == 0 and str(v) == "-0.0",
    "infinity": lambda v: is_exact(v, float) and math.isinf(v),
    "a str": lambda v: is_exact(v, str),
    "bytes": lambda v: is_exact(v, bytes),
    "None": lambda v: v is None,
    "an enum member reference": lambda v: isinstance(v, EnumRef),
    "a hashable int subclass overriding eq": lambda v: is_eq_subclass(v, int, True),
    "an unhashable int subclass overriding eq": lambda v: is_eq_subclass(v, int, False),
    "a hashable str subclass overriding eq": lambda v: is_eq_subclass(v, str, True),
    "an unhashable str subclass overriding eq": lambda v: is_eq_subclass(v, str, False),
}


def function_in(module, source):
    """A function made from `source` (one `def f`) whose globals are `module`'s."""
    scratch = {}
    exec(source, scratch)  # noqa: S102 - a tiny function body written in this file
    return types.FunctionType(scratch["f"].__code__, module.__dict__)


def test_the_harness_numbers_the_fixture_lines_as_python_does():
    # Python breaks lines only at \n, \r\n and \r: universal newlines, as `ast` line numbers.
    text = FIXTURE.read_text(encoding="utf-8")
    python_lines = io.StringIO(text, newline=None).readlines()
    lines = _fixture_lines()
    functions = [node for node in ast.parse(text).body if isinstance(node, ast.FunctionDef)]

    misnumbered = {
        function.name: lines[function.lineno - 1]
        for function in functions
        if not lines[function.lineno - 1].startswith(f"def {function.name}(")
    }

    assert misnumbered == {}
    assert len(lines) == len(python_lines)


def test_every_function_knar_fixes_with_a_safe_fix_is_in_the_differential_test():
    expected = {
        case.name for case in expect_cases() if safe_fix_lines().intersection(case.chain_lines)
    }

    assert {case.name for case in fixable_cases()} == expected


def test_every_function_knar_fixes_with_an_unsafe_fix_is_in_the_unsafe_differential_test():
    expected = {
        case.name for case in expect_cases() if unsafe_fix_lines().intersection(case.chain_lines)
    }

    assert expected
    assert expected <= {case.name for case in fixable_cases(unsafe=True)}


def test_the_unsafe_fixable_cases_include_every_safe_fixable_case():
    safe = {case.name for case in fixable_cases()}
    unsafe = {case.name for case in fixable_cases(unsafe=True)}

    assert safe <= unsafe
    assert len(unsafe) > len(safe)


@pytest.mark.parametrize("name", ATTRIBUTE_SUBJECT_CASES)
def test_a_case_on_an_attribute_subject_is_in_the_unsafe_differential_test_only(name):
    assert name in {case.name for case in fixable_cases(unsafe=True)}
    assert name not in {case.name for case in fixable_cases()}
    assert set(case_for(name).chain_lines) <= unsafe_fix_lines()


@pytest.mark.parametrize("name", MODULE_ATTRIBUTE_CASES)
def test_a_case_on_an_imported_module_attribute_is_in_the_safe_differential_test(name):
    case = case_for(name)

    assert case.params == ()
    assert name in {case.name for case in fixable_cases()}
    assert set(case.chain_lines) <= safe_fix_lines()


def test_the_differential_test_has_functions_to_run():
    assert fixable_cases()
    assert fixable_cases(unsafe=True)


def test_every_reported_chain_line_of_the_fixture_is_a_diagnostic_of_knar():
    marked = {line for case in expect_cases() for line in case.chain_lines}

    assert marked - diagnostic_lines() == set()


def test_every_diagnostic_of_knar_on_the_fixture_is_a_chain_marked_expect():
    marked = {line for case in expect_cases() for line in case.chain_lines}

    assert diagnostic_lines() - marked == set()


def test_the_differential_test_is_parametrised_over_exactly_the_fixable_cases():
    module = importlib.import_module("test_knr001_fix_keeps_behaviour")
    cases_run = []
    for test in (
        module.test_the_fixed_function_does_what_the_original_did_on_generated_inputs,
        module.test_the_fixed_function_does_what_the_original_did_for_every_literal_its_chains_compare,
    ):
        marks = [mark for mark in test.pytestmark if mark.name == "parametrize"]
        assert len(marks) == 1
        cases_run.append(list(marks[0].args[1]))

    assert cases_run == [fixable_cases(), fixable_cases()]


def test_the_unsafe_differential_test_is_parametrised_over_exactly_the_unsafe_fixable_cases():
    module = importlib.import_module("test_knr001_fix_keeps_behaviour")
    cases_run = []
    for test in (
        module.test_the_unsafe_fixed_function_does_what_the_original_did_on_generated_inputs,
        module.test_the_unsafe_fixed_function_does_what_the_original_did_for_every_literal_its_chains_compare,
    ):
        marks = [mark for mark in test.pytestmark if mark.name == "parametrize"]
        assert len(marks) == 1
        cases_run.append(list(marks[0].args[1]))

    assert cases_run == [fixable_cases(unsafe=True), fixable_cases(unsafe=True)]


ZERO_ARGUMENT_FIXTURE = """\
import sys


def module_attribute_subject():
    # expect: KNR001
    if sys.platform == "a":
        return "first"
    elif sys.platform == "b":
        return "second"
    elif sys.platform in ("c", "d"):
        return "third"
    else:
        return "other"
"""


def test_a_case_without_parameters_is_run_once_with_no_arguments_before_and_after_the_fix(
    tmp_path,
):
    fixture = tmp_path / "KNR001.py"
    fixture.write_text(ZERO_ARGUMENT_FIXTURE, encoding="utf-8")
    rule = shared.RuleFixture("KNR001", fixture, "knr001_zero_argument")

    [case] = shared.expect_cases(rule)
    [fixable] = shared.fixable_cases(rule)
    generated = find(
        shared.arguments_for(rule, case, values()), lambda _: True, settings=FIND_SETTINGS
    )
    args = shared.shaped_arguments(rule, case)
    before = shared.run(shared.original_module(rule), case.name, args)
    after = shared.run(shared.fixed_module(rule), case.name, args)

    assert case.params == ()
    assert fixable == case
    assert generated == ()
    assert args == ()
    assert before.returned is not None
    assert after == before


def test_arguments_can_be_generated_for_every_fixable_function():
    failures = {}
    for case in fixable_cases(unsafe=True):
        try:
            args = find(arguments_for(case), lambda _: True, settings=FIND_SETTINGS)
        except ValueError as error:
            failures[case.name] = repr(error)
            continue
        if not isinstance(args, tuple) or len(args) != len(case.params):
            failures[case.name] = f"expected {len(case.params)} arguments, got {args!r}"

    assert failures == {}


@pytest.mark.parametrize("kind", REQUIRED_KINDS)
def test_generated_values_include(kind):
    value = find(values(), REQUIRED_KINDS[kind], settings=FIND_SETTINGS)

    assert REQUIRED_KINDS[kind](value)


def test_each_module_resolves_an_enum_reference_to_its_own_color():
    original, fixed = original_module(), fixed_module()

    assert materialise(EnumRef("RED"), original) is original.Color.RED
    assert materialise(EnumRef("RED"), fixed) is fixed.Color.RED
    assert original.Color is not fixed.Color


def test_an_enum_reference_inside_a_list_or_a_namespace_is_resolved_too():
    module = original_module()
    namespace = types.SimpleNamespace(kind=EnumRef("GREEN"))

    [member] = materialise([EnumRef("BLUE")], module)
    resolved = materialise(namespace, module)

    assert member is module.Color.BLUE
    assert resolved.kind is module.Color.GREEN


def test_running_tells_apart_two_functions_that_differ_only_in_what_they_return():
    module = original_module()
    one = function_in(module, "def f(x):\n    return 1\n")
    two = function_in(module, "def f(x):\n    return 2\n")

    a, b = run_function(one, module, (0,)), run_function(two, module, (0,))

    assert a != b
    assert (a.raised, a.calls) == (b.raised, b.calls)


@pytest.mark.parametrize(
    ("first", "second"),
    [
        ("raise ValueError('boom')", "raise KeyError('boom')"),
        ("raise ValueError('boom')", "raise ValueError('bang')"),
    ],
    ids=["another_type", "another_message"],
)
def test_running_tells_apart_two_functions_that_differ_only_in_the_exception(first, second):
    module = original_module()
    one = function_in(module, f"def f(x):\n    {first}\n")
    two = function_in(module, f"def f(x):\n    {second}\n")

    a, b = run_function(one, module, (0,)), run_function(two, module, (0,))

    assert a != b
    assert a.raised is not None
    assert b.raised is not None
    assert a.raised != b.raised
    assert (a.returned, a.calls) == (b.returned, b.calls)


def test_running_tells_apart_a_function_that_raises_from_one_that_returns_none():
    module = original_module()
    raises = function_in(module, "def f(x):\n    raise ValueError('boom')\n")
    returns = function_in(module, "def f(x):\n    return None\n")

    a, b = run_function(raises, module, (0,)), run_function(returns, module, (0,))

    assert a != b
    assert a.returned is None
    assert a.raised is not None
    assert b.returned == "None"
    assert b.raised is None
    assert a.calls == b.calls


@pytest.mark.parametrize(
    ("first", "second"),
    [
        ("CALLS.append('a')", "CALLS.append('b')"),
        ("CALLS.append('a')", "pass"),
        ("CALLS.append('a')", "CALLS.append('a'); CALLS.append('a')"),
    ],
    ids=["another_call", "no_call", "one_call_more"],
)
def test_running_tells_apart_two_functions_that_differ_only_in_the_calls_they_make(first, second):
    module = original_module()
    one = function_in(module, f"def f(x):\n    {first}\n    return 1\n")
    two = function_in(module, f"def f(x):\n    {second}\n    return 1\n")

    a, b = run_function(one, module, (0,)), run_function(two, module, (0,))

    assert a != b
    assert (a.returned, a.raised) == (b.returned, b.raised)


def test_running_the_same_function_twice_gives_the_same_outcome_because_the_calls_are_cleared():
    module = original_module()
    call = function_in(module, "def f(x):\n    CALLS.append('a')\n    return x\n")

    first = run_function(call, module, (3,))
    second = run_function(call, module, (3,))

    assert first == second
    assert first.returned == "3"


def test_running_a_fixture_function_by_name_matches_running_the_same_function_object():
    module = original_module()
    name = fixable_cases()[0].name
    case_args = find(arguments_for(fixable_cases()[0]), lambda _: True, settings=FIND_SETTINGS)

    by_name = run(module, name, case_args)
    by_object = run_function(getattr(module, name), module, case_args)

    assert by_name == by_object
