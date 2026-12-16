"""KNR001 must leave a chain alone when a mechanical `match` would behave differently.

For each behaviour bail-out the naive conversion is shown to differ from the chain on a concrete
input (found by hypothesis, plus an explicit example), and knar is shown to keep the function as
it is in the fixture.
"""

import ast
import sys

import pytest
from hypothesis import find, settings
from knr001_harness import (
    FIXTURE,
    arguments_for,
    case_for,
    eq_int,
    eq_str,
    fixed_source,
    knar_diagnostics,
    knar_fix,
    module_from_source,
    naive_function,
    original_module,
    run,
    run_function,
    safe_fix_lines,
    unsafe_fix_lines,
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
    "equals_singletons",
    "equals_none_flipped",
    "singletons_in_membership",
    "in_set",
]

# (function, one input on which the naive `match` differs from the chain, built lazily because the
# recipes come from the harness).
EXPLICIT_EXAMPLES = {
    # `1 == True`, but `case True:` is an identity test.
    "equals_singletons": lambda: (1,),
    # `status == None` is answered by the str subclass, `case None:` never asks it.
    "equals_none_flipped": lambda: (eq_str("x", "always", True),),
    # Only `x == True` holds; the arm `== 1` before it does not.
    "equals_true_in_the_second_arm": lambda: (OnlyEqualsTrue(),),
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


# --- A property subject: `obj.kind` is read once by a `match`, once per arm by the chain -------

# The fixture functions whose subject is an attribute of a parameter, and so Unsafe to fix.
ATTRIBUTE_SUBJECTS = [
    "attribute_subject",
    "deep_attribute_subject",
    "partial_attribute_subject",
    "from_import_attribute_subject",
    "nested_module_attribute_subject",
]


class ReadsDifferently:
    """`kind` is a property that answers the next value of `reads` on every read."""

    def __init__(self, *reads):
        self._reads = iter(reads)

    @property
    def kind(self):
        return next(self._reads)


def test_a_mechanical_match_answers_differently_from_the_chain_on_a_property_subject():
    # The chain reads `kind` per arm: "x" fails `== "a"`, then "b" is the second arm's value.
    chain = run(original_module(), "attribute_subject", (ReadsDifferently("x", "b", "c"),))
    naive = run_function(
        naive_function("attribute_subject"),
        original_module(),
        (ReadsDifferently("x", "b", "c"),),
    )

    assert chain.returned == repr("second")
    assert naive.returned == repr(None)
    assert naive != chain


@pytest.mark.parametrize("name", ATTRIBUTE_SUBJECTS)
def test_knar_labels_the_fix_of_an_attribute_subject_unsafe(name):
    rows = set(case_for(name).chain_lines)

    assert rows
    assert rows <= unsafe_fix_lines()
    assert rows.isdisjoint(safe_fix_lines())


@pytest.mark.parametrize("name", ATTRIBUTE_SUBJECTS)
def test_knar_leaves_a_function_with_an_attribute_subject_exactly_as_it_was_without_unsafe_fixes(
    name,
):
    before = function_source(FIXTURE.read_text(encoding="utf-8"), name)

    after = function_source(fixed_source(), name)

    assert after == before


# --- The imported-module subset of attribute subjects: `M.a` stays Safe --------------------------

MODULE_ATTRIBUTE_CHAIN = """\
def classify({parameter}):
{prefix}    if sys.platform == "a":
        return "first"
    elif sys.platform == "b":
        return "second"
    elif sys.platform in ("c", "d"):
        return "third"
"""


def module_attribute_source(imports, *, parameter="", prefix="", after=""):
    chain = MODULE_ATTRIBUTE_CHAIN.format(parameter=parameter, prefix=prefix)
    return f"{imports}\n\n{chain}{after}"


# A module that binds `sys` only by plain `import` keeps a Safe fix; every other binding of the
# name, at any scope, makes the subject something syntax cannot vouch for.
MODULE_ATTRIBUTE_SOURCES = {
    "imported": (module_attribute_source("import sys"), "safe"),
    "imported_twice": (module_attribute_source("import sys\nimport sys"), "safe"),
    "rebound_by_an_assignment": (module_attribute_source("import sys\n\nsys = object()"), "unsafe"),
    "rebound_by_a_for": (
        module_attribute_source("import sys\n\nfor sys in ():\n    pass"),
        "unsafe",
    ),
    "rebound_by_a_from_import": (
        module_attribute_source("import sys\nfrom os import path as sys"),
        "unsafe",
    ),
    "rebound_by_a_star_import": (module_attribute_source("import sys\nfrom os import *"), "unsafe"),
    "deleted": (module_attribute_source("import sys\n\ndel sys"), "unsafe"),
    "assigned_through_global": (
        module_attribute_source(
            "import sys",
            after="\n\ndef reset():\n    global sys\n    sys = None\n",
        ),
        "unsafe",
    ),
    "a_parameter_of_the_function": (
        module_attribute_source("import sys", parameter="sys"),
        "unsafe",
    ),
    "a_local_of_the_function": (
        module_attribute_source("import sys", prefix="    sys = object()\n"),
        "unsafe",
    ),
}


@pytest.mark.parametrize("label", MODULE_ATTRIBUTE_SOURCES)
def test_the_fix_of_a_module_attribute_subject_is_safe_only_when_the_module_is_bound_by_import(
    label,
):
    source, applicability = MODULE_ATTRIBUTE_SOURCES[label]

    diagnostics = knar_diagnostics(source)

    assert len(diagnostics) == 1
    assert diagnostics[0]["fix"]["applicability"] == applicability


@pytest.mark.parametrize("label", MODULE_ATTRIBUTE_SOURCES)
def test_knar_applies_the_fix_of_a_module_attribute_subject_without_unsafe_fixes_only_if_safe(
    label,
):
    source, applicability = MODULE_ATTRIBUTE_SOURCES[label]

    changed = knar_fix(source) != source

    assert changed == (applicability == "safe")


# --- What Safe means: the comparisons of the chain do not rebind the subject --------------------

# A name subject keeps a Safe fix by decision, under one assumption written in "What Safe means"
# (knar-build-guide.md section 6): the comparisons of the chain do not rebind the subject. Each
# module below breaks it: `Rebinding(0) == 1` rebinds `status` to 2 and answers False. The chain
# reads `status` again for its second arm and finds 2; a `match` reads the subject once.
REBINDING_HEAD = """\
class Rebinding(int):
    def __eq__(self, other):
        {rebind}
        return False

    __hash__ = None
"""

REBINDING_CHAIN = """\
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    else:
        return "other"
"""

REBINDING_MODULES = {
    "global": (
        REBINDING_HEAD.format(rebind="global status\n        status = 2")
        + """

status = 0


def classify():
"""
        + REBINDING_CHAIN
        + """

def scenario():
    global status
    status = Rebinding(0)
    return classify()
"""
    ),
    "nonlocal": (
        """\
def scenario():
    status = None

    class Rebinding(int):
        def __eq__(self, other):
            nonlocal status
            status = 2
            return False

        __hash__ = None

    status = Rebinding(0)
"""
        + REBINDING_CHAIN
    ),
    "f_locals": (
        "import sys\n\n\n"
        + REBINDING_HEAD.format(rebind='sys._getframe(1).f_locals["status"] = 2')
        + """

def scenario():
    status = Rebinding(0)
"""
        + REBINDING_CHAIN
    ),
}

REBINDING_LABELS = [
    "global",
    "nonlocal",
    pytest.param(
        "f_locals",
        marks=pytest.mark.skipif(
            sys.version_info < (3, 13),
            reason="a write to f_locals reaches the fast locals only from Python 3.13 (PEP 667)",
        ),
    ),
]


def rebinding_outcomes(label):
    source = REBINDING_MODULES[label]
    original = module_from_source(source, f"knr001_rebinding_{label}")
    fixed = module_from_source(knar_fix(source), f"knr001_rebinding_{label}_fixed")
    return run(original, "scenario", ()), run(fixed, "scenario", ())


@pytest.mark.parametrize("label", REBINDING_LABELS)
def test_safe_fix_assumes_the_comparisons_do_not_rebind_the_subject_so_the_fixed_function_differs(
    label,
):
    """The documented assumption of a Safe fix ("What Safe means", knar-build-guide.md section 6).

    A rebinding `__eq__` is the case it excludes: the chain and its fix answer differently. The
    test names the contract, so a change to it is deliberate."""
    chain, fixed = rebinding_outcomes(label)

    assert chain.returned == repr("two")
    assert fixed.returned == repr("other")
    assert fixed != chain


@pytest.mark.parametrize("label", list(REBINDING_MODULES))
def test_safe_fix_assumes_the_comparisons_do_not_rebind_the_subject_and_knar_gives_a_safe_fix(
    label,
):
    """A name subject is Safe at every scope, by decision (B1): see "What Safe means",
    knar-build-guide.md section 6."""
    source = REBINDING_MODULES[label]

    diagnostics = knar_diagnostics(source)

    assert len(diagnostics) == 1
    assert diagnostics[0]["fix"]["applicability"] == "safe"
    assert knar_fix(source) != source
