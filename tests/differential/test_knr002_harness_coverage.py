"""The differential harness must cover what knar fixes, and must be able to see a difference.

Everything here is derived from the fixture and from knar's own json output, never from a list
of names written by hand (the two functions whose Unsafe fix changes behaviour are the exception:
they are named in `test_knr002_bail_outs`).
"""

import abc
import ast
import collections.abc
import decimal
import fractions
import importlib
import math
import numbers
import sys
import types

import differential_harness as shared
import pytest
from hypothesis import find, settings
from knr002_harness import (
    FIXTURE,
    arguments_for,
    case_for,
    chain_instances,
    diagnostic_lines,
    expect_cases,
    fix_lines,
    fixable_cases,
    fixed_module,
    fixed_source,
    materialise,
    original_module,
    run,
    run_function,
    values,
)
from test_knr002_bail_outs import UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR

FIND_SETTINGS = settings(max_examples=3000, derandomize=True, database=None)

# A chain on an attribute of a parameter or of a `from`-imported name, or a two-level chain: Unsafe.
ATTRIBUTE_SUBJECT_CASES = [
    "attribute_subject",
    "deep_attribute_subject",
    "parenthesised_attribute_subject",
    "partial_attribute_subject",
    "from_import_attribute_subject",
    "nested_module_attribute_subject",
]
# `M.a` with `M` bound only by `import`: Safe, and a case without parameters.
MODULE_ATTRIBUTE_CASES = ["module_attribute_subject", "aliased_module_attribute_subject"]

FIXTURE_CLASSES = [
    "Shape",
    "Circle",
    "Point",
    "Guarded",
    "WithMeta",
    "Decorated",
    "Twice",
    "Configured",
    "Reassigned",
    "Describer",
]

BUILTIN_SUBCLASS_BASES = [int, float, str, bytes, list, tuple, dict, set, frozenset]


def is_stdlib(cls):
    return cls.__module__.split(".")[0] in sys.stdlib_module_names


def is_exact(value, kind):
    return type(value) is kind


def is_eq_subclass(value, base, hashable):
    return (
        issubclass(type(value), base)
        and type(value) not in (base, bool)
        and (type(value).__hash__ is not None) == hashable
    )


def is_subclass_instance(value, base):
    """An instance of a class made by the harness (not the stdlib) that derives from `base`."""
    return (
        issubclass(type(value), base)
        and type(value) not in (base, bool)
        and not is_stdlib(type(value))
    )


def all_classes():
    pending, seen = [object], set()
    while pending:
        cls = pending.pop()
        # `type.__subclasses__(cls)`: for `cls is type` the bare method needs an argument
        for sub in type.__subclasses__(cls):
            if sub not in seen:
                seen.add(sub)
                pending.append(sub)
    return seen


def is_subclass_or_false(cls, candidate):
    """`issubclass(cls, candidate)`, or False when `candidate` refuses the question (a Protocol
    that is not runtime-checkable raises TypeError)."""
    try:
        return issubclass(cls, candidate)
    except TypeError:
        return False


def is_accepted_by_a_custom_subclasshook(value):
    cls = type(value)
    if is_stdlib(cls) or cls.__module__ in (original_module().__name__, "knr002_fixed"):
        return False
    return any(
        "__subclasshook__" in vars(candidate)
        and not is_stdlib(candidate)
        and candidate not in cls.__mro__
        and is_subclass_or_false(cls, candidate)
        for candidate in all_classes()
        if isinstance(candidate, abc.ABCMeta)
    )


def class_override(value, module_name):
    """The class a value claims through `__class__` when it is not its type, by module name."""
    claimed = value.__class__
    return claimed is not type(value) and claimed.__module__ == module_name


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
    "a hashable int subclass overriding eq": lambda v: is_eq_subclass(v, int, True),
    "an unhashable int subclass overriding eq": lambda v: is_eq_subclass(v, int, False),
    "a hashable str subclass overriding eq": lambda v: is_eq_subclass(v, str, True),
    "an unhashable str subclass overriding eq": lambda v: is_eq_subclass(v, str, False),
    "a plain list": lambda v: is_exact(v, list),
    "a plain tuple": lambda v: is_exact(v, tuple),
    "a plain dict": lambda v: is_exact(v, dict),
    "a plain set": lambda v: is_exact(v, set),
    "a plain frozenset": lambda v: is_exact(v, frozenset),
    "a bytearray": lambda v: is_exact(v, bytearray),
    "a complex": lambda v: is_exact(v, complex),
    "a bare object": lambda v: is_exact(v, object),
    "a class object": lambda v: issubclass(type(v), type),
    "a concrete Mapping": lambda v: (
        collections.abc.Mapping in type(v).__mro__ and not issubclass(type(v), dict)
    ),
    "a concrete Sequence": lambda v: (
        collections.abc.Sequence in type(v).__mro__ and not is_stdlib(type(v))
    ),
    "a Number virtual subclass": lambda v: (
        issubclass(type(v), numbers.Number)
        and numbers.Number not in type(v).__mro__
        and not is_stdlib(type(v))
    ),
    "a Fraction": lambda v: is_exact(v, fractions.Fraction),
    "a Decimal": lambda v: is_exact(v, decimal.Decimal),
    "an instance accepted by a custom __subclasshook__": is_accepted_by_a_custom_subclasshook,
    "an object whose __class__ is a builtin class": lambda v: class_override(v, "builtins"),
    "an object whose __class__ is a fixture class": lambda v: class_override(
        v, original_module().__name__
    ),
    **{
        f"an instance of a {base.__name__} subclass": (
            lambda v, base=base: is_subclass_instance(v, base)
        )
        for base in BUILTIN_SUBCLASS_BASES
    },
}


def function_in(module, source):
    """A function made from `source` (one `def f`) whose globals are `module`'s."""
    scratch = {}
    exec(source, scratch)  # noqa: S102 - a tiny function body written in this file
    return types.FunctionType(scratch["f"].__code__, module.__dict__)


def function_node(text, name):
    """The `def` of a function, or of `"Class.method"`, in the module text."""
    class_name, dot, method = name.partition(".")
    for node in ast.parse(text).body:
        if not dot and isinstance(node, ast.FunctionDef) and node.name == name:
            return node
        if dot and isinstance(node, ast.ClassDef) and node.name == class_name:
            for item in node.body:
                if isinstance(item, ast.FunctionDef) and item.name == method:
                    return item
    raise AssertionError(f"{name} is not defined")


def function_source(text, name):
    return ast.get_source_segment(text, function_node(text, name))


def flatten(classinfo):
    if isinstance(classinfo, tuple):
        return [cls for item in classinfo for cls in flatten(item)]
    if isinstance(classinfo, types.UnionType):
        return list(classinfo.__args__)
    return [classinfo]


def chain_classes(case):
    """Every class a chain of the case checks, resolved in the original module (a tuple constant
    or a union alias by member); a name the module does not define, such as a class local to the
    function, is left out."""
    module = original_module()
    function = function_node(FIXTURE.read_text(encoding="utf-8"), case.name)
    classes = []
    for head in ast.walk(function):
        if not (isinstance(head, ast.If) and head.lineno in case.chain_lines):
            continue
        arm = head
        while True:
            for call in ast.walk(arm.test):
                if isinstance(call, ast.Call) and len(call.args) == 2:
                    try:
                        classinfo = eval(ast.unparse(call.args[1]), module.__dict__)
                    except NameError:
                        continue
                    classes.extend(flatten(classinfo))
            if len(arm.orelse) == 1 and isinstance(arm.orelse[0], ast.If):
                arm = arm.orelse[0]
            else:
                break
    return classes


def seen_in(module, predicate):
    return lambda recipe: predicate(materialise(recipe, module))


def parametrised_cases(test):
    marks = [mark for mark in test.pytestmark if mark.name == "parametrize"]
    assert len(marks) == 1
    return list(marks[0].args[1])


def logging_recipe():
    """A value of `values()` whose `__class__` is overridden: reading it is logged."""
    return find(
        values(),
        seen_in(original_module(), lambda v: v.__class__ is not type(v)),
        settings=FIND_SETTINGS,
    )


# --- The rows of the fixture and of knar -----------------------------------------------------


def test_every_reported_chain_line_of_the_fixture_is_a_diagnostic_of_knar():
    marked = {line for case in expect_cases() for line in case.chain_lines}

    assert marked - diagnostic_lines() == set()


def test_every_diagnostic_of_knar_on_the_fixture_is_a_chain_marked_expect():
    marked = {line for case in expect_cases() for line in case.chain_lines}

    assert diagnostic_lines() - marked == set()


def test_every_function_knar_fixes_with_a_safe_fix_is_in_the_differential_test():
    names = {case.name for case in fixable_cases()}
    cases_of_row = {
        row: {case.name for case in expect_cases() if row in case.chain_lines}
        for row in fix_lines("safe")
    }

    assert all(cases_of_row.values())
    assert {row: cases for row, cases in cases_of_row.items() if not cases <= names} == {}


def test_every_function_knar_fixes_with_an_unsafe_fix_is_in_the_unsafe_differential_test():
    names = {case.name for case in fixable_cases(unsafe=True)}
    cases_of_row = {
        row: {case.name for case in expect_cases() if row in case.chain_lines}
        for row in fix_lines("unsafe")
    }

    assert all(cases_of_row.values())
    assert {row: cases for row, cases in cases_of_row.items() if not cases <= names} == {}


def test_the_differential_tests_have_functions_to_run():
    assert fixable_cases()
    assert fixable_cases(unsafe=True)


def test_the_unsafe_fixable_cases_include_every_safe_fixable_case():
    safe = [case.name for case in fixable_cases()]
    unsafe = {case.name for case in fixable_cases(unsafe=True)}

    assert set(safe) <= unsafe
    assert len(unsafe) > len(safe)


@pytest.mark.parametrize("name", ATTRIBUTE_SUBJECT_CASES)
def test_a_case_on_an_attribute_subject_is_in_the_unsafe_differential_test_only(name):
    assert name in {case.name for case in fixable_cases(unsafe=True)}
    assert name not in {case.name for case in fixable_cases()}
    assert set(case_for(name).chain_lines) <= fix_lines("unsafe")
    assert name not in UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR


@pytest.mark.parametrize("name", MODULE_ATTRIBUTE_CASES)
def test_a_case_on_an_imported_module_attribute_is_in_the_safe_differential_test(name):
    case = case_for(name)

    assert case.params == ()
    assert name in {case.name for case in fixable_cases()}
    assert set(case.chain_lines) <= fix_lines("safe")


def test_the_functions_whose_unsafe_fix_changes_behaviour_are_unsafe_fixable_only():
    excluded = set(UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR)

    assert excluded <= {case.name for case in fixable_cases(unsafe=True)}
    assert excluded.isdisjoint(case.name for case in fixable_cases())


# --- The parametrisation of the differential test --------------------------------------------


def test_the_differential_tests_are_parametrised_over_exactly_the_safe_fixable_cases():
    module = importlib.import_module("test_knr002_fix_keeps_behaviour")
    cases_run = [
        parametrised_cases(test)
        for test in (
            module.test_the_fixed_function_does_what_the_original_did_on_generated_inputs,
            module.test_the_fixed_function_does_what_the_original_did_for_every_instance_its_chains_check,
        )
    ]

    assert cases_run == [fixable_cases(), fixable_cases()]


def test_the_differential_tests_are_parametrised_over_exactly_the_unsafe_fixable_cases():
    module = importlib.import_module("test_knr002_fix_keeps_behaviour")
    cases_run = [
        parametrised_cases(test)
        for test in (
            module.test_the_unsafe_fixed_function_does_what_the_original_did_on_generated_inputs,
            module.test_the_unsafe_fixed_function_does_what_the_original_did_for_every_instance_its_chains_check,
        )
    ]
    expected = [
        case
        for case in fixable_cases(unsafe=True)
        if case.name not in UNSAFE_FIXES_THAT_CHANGE_BEHAVIOUR
    ]

    assert cases_run == [expected, expected]


@pytest.mark.parametrize("unsafe", [False, True], ids=["safe", "unsafe"])
def test_a_function_with_only_display_only_or_no_fix_chains_is_unchanged_by_the_fix(unsafe):
    applied = fix_lines("safe") | fix_lines("unsafe")
    unfixed = [case for case in expect_cases() if applied.isdisjoint(case.chain_lines)]
    original = FIXTURE.read_text(encoding="utf-8")
    fixed = fixed_source(unsafe)

    assert unfixed
    assert any(fix_lines("display-only").intersection(case.chain_lines) for case in unfixed)
    assert [
        case.name
        for case in unfixed
        if function_source(fixed, case.name) != function_source(original, case.name)
    ] == []
    assert {case.name for case in unfixed}.isdisjoint(case.name for case in fixable_cases(unsafe))


def test_both_fixed_sources_import_on_the_running_python():
    safe, unsafe = fixed_module(), fixed_module(unsafe=True)

    assert (safe.__name__, unsafe.__name__) == ("knr002_fixed", "knr002_unsafe_fixed")
    assert safe is not original_module()
    assert unsafe is not safe
    assert callable(safe.one_class_per_arm)
    assert callable(unsafe.one_class_per_arm)


# --- Methods ---------------------------------------------------------------------------------


def test_a_method_is_a_case_named_after_its_class_without_self():
    [case] = [case for case in expect_cases() if case.name == "Describer.describe"]

    assert case.params == ("value",)
    assert case.chain_lines
    assert case_for("Describer.describe") == case


def test_a_method_runs_on_a_fresh_instance_of_the_module_class():
    module = original_module()

    number, text, other = (run(module, "Describer.describe", (arg,)) for arg in (5, "x", 2.5))
    again = run(module, "Describer.describe", (6,))

    assert number.raised is None
    assert len({number.returned, text.returned, other.returned}) == 3
    assert again.returned == number.returned


def test_a_fixed_method_is_run_on_the_class_of_its_own_module():
    original, fixed = original_module(), fixed_module()

    assert run(fixed, "Describer.describe", (5,)) == run(original, "Describer.describe", (5,))
    assert fixed.Describer is not original.Describer


# --- Inputs ----------------------------------------------------------------------------------


ZERO_ARGUMENT_FIXTURE = """\
import sys


def module_attribute_subject():
    # expect: KNR002
    if isinstance(sys.platform, int):
        return "int"
    elif isinstance(sys.platform, str):
        return "str"
    elif isinstance(sys.platform, (list, tuple)):
        return "sequence"
    else:
        return "other"
"""


def test_a_case_without_parameters_is_run_once_with_no_arguments_before_and_after_the_fix(
    tmp_path,
):
    fixture = tmp_path / "KNR002.py"
    fixture.write_text(ZERO_ARGUMENT_FIXTURE, encoding="utf-8")
    rule = shared.RuleFixture(
        "KNR002",
        fixture,
        "knr002_zero_argument",
        knar_args=("--target-version", "py310"),
    )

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
    value = find(values(), seen_in(original_module(), REQUIRED_KINDS[kind]), settings=FIND_SETTINGS)

    assert REQUIRED_KINDS[kind](materialise(value, original_module()))


@pytest.mark.parametrize("name", FIXTURE_CLASSES)
def test_generated_values_include_an_instance_of_each_fixture_class_in_the_module_run(name):
    original, fixed = original_module(), fixed_module()

    recipe = find(
        values(),
        seen_in(original, lambda v: type(v) is getattr(original, name)),
        settings=FIND_SETTINGS,
    )

    assert type(materialise(recipe, original)) is getattr(original, name)
    assert type(materialise(recipe, fixed)) is getattr(fixed, name)
    assert getattr(fixed, name) is not getattr(original, name)


@pytest.mark.parametrize("case", expect_cases(), ids=lambda case: case.name)
def test_there_is_an_instance_of_a_class_every_case_checks(case):
    assert chain_instances(case)


@pytest.mark.parametrize("case", expect_cases(), ids=lambda case: case.name)
def test_an_instance_of_a_case_makes_the_isinstance_of_some_arm_true(case):
    module = original_module()
    instances = [materialise(recipe, module) for recipe in chain_instances(case)]
    classes = chain_classes(case)

    assert classes
    assert any(isinstance(instance, cls) for instance in instances for cls in classes)


@pytest.mark.parametrize("case", expect_cases(), ids=lambda case: case.name)
def test_there_is_an_instance_of_every_class_the_chains_of_a_case_check(case):
    module = original_module()
    instances = [materialise(recipe, module) for recipe in chain_instances(case)]

    missing = [
        cls for cls in chain_classes(case) if not any(isinstance(item, cls) for item in instances)
    ]

    assert missing == []


# --- Running ---------------------------------------------------------------------------------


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


def test_running_tells_apart_a_function_that_reads_an_overridden_class_once_from_one_that_reads_it_twice():
    module = original_module()
    recipe = logging_recipe()
    once = function_in(module, "def f(x):\n    x.__class__\n    return 1\n")
    twice = function_in(module, "def f(x):\n    x.__class__\n    x.__class__\n    return 1\n")

    a, b = run_function(once, module, (recipe,)), run_function(twice, module, (recipe,))

    assert a != b
    assert (a.returned, a.raised) == (b.returned, b.raised)


def test_running_tells_apart_a_function_that_reads_an_overridden_class_from_one_that_does_not():
    module = original_module()
    recipe = logging_recipe()
    reads = function_in(module, "def f(x):\n    x.__class__\n    return 1\n")
    ignores = function_in(module, "def f(x):\n    return 1\n")

    a, b = run_function(reads, module, (recipe,)), run_function(ignores, module, (recipe,))

    assert a != b
    assert (a.returned, a.raised) == (b.returned, b.raised)


def test_running_the_same_function_twice_gives_the_same_outcome_because_the_log_is_cleared():
    module = original_module()
    recipe = logging_recipe()
    read = function_in(module, "def f(x):\n    x.__class__\n    return 1\n")

    first = run_function(read, module, (recipe,))
    second = run_function(read, module, (recipe,))

    assert first == second


def test_running_a_fixture_function_by_name_matches_running_the_same_function_object():
    module = original_module()
    case = fixable_cases()[0]
    case_args = find(arguments_for(case), lambda _: True, settings=FIND_SETTINGS)

    by_name = run(module, case.name, case_args)
    by_object = run_function(getattr(module, case.name), module, case_args)

    assert by_name == by_object
