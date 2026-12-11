"""Differential harness for KNR002 on two-arm chains, linted with `min-branches = 2`.

Binds `differential_harness` to `KNR002_two_arms.py`, linted with `--target-version py310` under a
`knar.toml` that sets `[rules.isinstance-chain-to-match] min-branches = 2`. The inputs are those of
`knr002_harness` (builtin subclasses, ABC instances, objects that claim another `__class__`, logged
in `knr002_harness.LOG`), with this fixture's own classes in place of the KNR002 fixture's; run the
functions with `knr002_harness.run`, which compares that log too.
"""

from __future__ import annotations

import ast
import dataclasses
import functools

import differential_harness as shared
from differential_harness import REPO_ROOT, Case, RuleFixture
from hypothesis import strategies as st
from hypothesis.strategies import SearchStrategy
from knr002_harness import (
    CLAIMS,
    ClassInstance,
    ClassRef,
    DisguisedAs,
    _abc_instances,
    _builtin_subclass_instances,
    _flatten,
    _samples,
    compared_constants,
)

__all__ = [
    "CONFIG",
    "RULE",
    "arguments_for",
    "chain_constants",
    "chain_instances",
    "values",
    "without_config",
]

CONFIG = "[rules.isinstance-chain-to-match]\nmin-branches = 2\n"

RULE = RuleFixture(
    "KNR002",
    REPO_ROOT / "resources/test/fixtures/KNR002_two_arms.py",
    "knr002_two_arms",
    methods=True,
    knar_args=("--target-version", "py310"),
    config=CONFIG,
)


def without_config(rule: RuleFixture = RULE) -> RuleFixture:
    """The same fixture and arguments without a `knar.toml` (knar's default `min-branches`),
    under its own module prefix and temp directory."""
    return dataclasses.replace(rule, module_prefix=f"{rule.module_prefix}_default", config="")


@functools.cache
def fixture_classes() -> tuple[str, ...]:
    """The names of the fixture's top-level classes (each takes no argument)."""
    tree = ast.parse(shared.fixture_text(RULE))
    return tuple(node.name for node in tree.body if isinstance(node, ast.ClassDef))


# ---------------------------------------------------------------------------------------------
# Generated inputs
# ---------------------------------------------------------------------------------------------


def _plain_containers() -> list[SearchStrategy]:
    ints = st.integers(-2, 2)
    return [
        st.lists(ints, max_size=2),
        st.lists(ints, max_size=2).map(tuple),
        st.dictionaries(st.integers(0, 2), ints, max_size=2),
        st.sets(ints, max_size=2),
        st.frozensets(ints, max_size=2),
        st.binary(max_size=3).map(bytearray),
        st.complex_numbers(allow_nan=False, allow_infinity=False),
        st.builds(object),
        st.sampled_from([int, str, float, bool, type, object, list, tuple]),
        st.sampled_from([ClassRef(name) for name in fixture_classes()]),
    ]


def _base_values() -> SearchStrategy:
    claims = [*CLAIMS, *fixture_classes()]
    return st.one_of(
        *shared.base_strategies(
            [
                *_plain_containers(),
                *_builtin_subclass_instances(),
                *_abc_instances(),
                st.sampled_from([DisguisedAs(claim) for claim in claims]),
                st.sampled_from([ClassInstance(name) for name in fixture_classes()]),
            ]
        )
    )


def values(case: Case | None = None) -> SearchStrategy:
    """One input recipe: scalars, builtin subclasses, containers, ABC instances, `__class__`
    overrides, instances of the fixture's classes; with `case`, also `chain_instances(case)` and
    `chain_constants(case)`."""
    base = _base_values()
    if case is None:
        return base
    heavy = st.sampled_from(chain_instances(case))
    constants = chain_constants(case)
    if not constants:
        return st.one_of(base, heavy, heavy, heavy)
    compared = st.sampled_from(constants)
    return st.one_of(base, heavy, heavy, heavy, compared, compared)


@functools.cache
def _checked_classes(case: Case) -> tuple[type, ...]:
    """Every class the `isinstance` calls of the case's function name, resolved in the original
    module; a name the module does not define is left out."""
    module_names = vars(shared.original_module(RULE))
    found: dict[type, None] = {}
    for node in ast.walk(shared.functions(RULE)[case.name]):
        if not (
            isinstance(node, ast.Call)
            and isinstance(node.func, ast.Name)
            and node.func.id == "isinstance"
            and len(node.args) == 2
        ):
            continue
        try:
            classinfo = eval(ast.unparse(node.args[1]), module_names)
        except NameError:
            continue
        found.update((cls, None) for cls in _flatten(classinfo) if isinstance(cls, type))
    return tuple(found)


def _instances_of(cls: type) -> list[object]:
    module = shared.original_module(RULE)
    if cls.__module__ == module.__name__ and getattr(module, cls.__name__, None) is cls:
        return [ClassInstance(cls.__name__)]
    samples = _samples()
    if cls in samples:
        return samples[cls]
    return [cls()]


def chain_instances(case: Case) -> list[object]:
    """Recipes of at least one instance of every class the case's chains check."""
    found: dict[tuple[type, str], object] = {}
    for cls in _checked_classes(case):
        for instance in _instances_of(cls):
            found.setdefault((type(instance), repr(instance)), instance)
    return list(found.values())


@functools.cache
def chain_constants(case: Case) -> list[object]:
    """Inputs that reach a non-`isinstance` arm: the constants the case's function compares, and
    an `EqualTo` of each (see `knr002_harness.compared_constants`)."""
    return compared_constants(RULE, case)


def arguments_for(case: Case) -> SearchStrategy[tuple]:
    """One recipe per param of `case`, shaped by how the function uses it."""
    return shared.arguments_for(RULE, case, values(case))
