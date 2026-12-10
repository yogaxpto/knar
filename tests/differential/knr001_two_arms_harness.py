"""Differential harness for KNR001 on two-arm chains, linted with `min-branches = 2`.

Binds `differential_harness` to two fixtures, each linted under a `knar.toml` that sets
`[rules.if-chain-to-match] min-branches = 2`: `KNR001_two_arms.py` with `--target-version py310`
(the `match` fix, Safe) and `KNR001_py39_two_arms.py` with `--target-version py39` (the dict
dispatch fix, Unsafe). Every helper takes the rule first.

Inputs: the shared scalars, a reference to each member of each enum of the fixture and, with high
weight, the literals a chain compares. The `eq_int` / `eq_str` subclasses only for the `match`
fix: a dict lookup asks `__hash__` before `__eq__`, so the dispatch differs on them by design (see
`knr001_dispatch_harness`).

Written for Python 3.8 and later (the dispatch tests run there): no `match`, no `X | Y` at
runtime, no `functools.cache`.
"""

from __future__ import annotations

import ast
import dataclasses
import enum
import functools
import math
import types
from dataclasses import dataclass

import differential_harness as shared
from differential_harness import EQ_MODES, REPO_ROOT, Case, RuleFixture, eq_int, eq_str
from hypothesis import strategies as st
from hypothesis.strategies import SearchStrategy

__all__ = [
    "CONFIG",
    "DISPATCH_RULE",
    "MATCH_RULE",
    "EnumRef",
    "arguments_for",
    "chain_values",
    "values",
    "without_config",
]

CONFIG = "[rules.if-chain-to-match]\nmin-branches = 2\n"

MATCH_RULE = RuleFixture(
    "KNR001",
    REPO_ROOT / "resources/test/fixtures/KNR001_two_arms.py",
    "knr001_two_arms",
    knar_args=("--target-version", "py310"),
    config=CONFIG,
)
DISPATCH_RULE = RuleFixture(
    "KNR001",
    REPO_ROOT / "resources/test/fixtures/KNR001_py39_two_arms.py",
    "knr001_dispatch_two_arms",
    knar_args=("--target-version", "py39"),
    config=CONFIG,
)

# The rules whose fix keeps the behaviour on `eq_int` / `eq_str` inputs too.
_EQ_SUBCLASSES_KEEP_BEHAVIOUR = frozenset({MATCH_RULE})

LITERAL_TYPES = (int, float, complex, str, bytes, bool, type(None))


def without_config(rule: RuleFixture) -> RuleFixture:
    """The same fixture and arguments without a `knar.toml` (knar's default `min-branches`),
    under its own module prefix and temp directory."""
    return dataclasses.replace(rule, module_prefix=f"{rule.module_prefix}_default", config="")


@dataclass(frozen=True)
class EnumRef(shared.Recipe):
    """Recipe for `module.<enum_name>[member]`, made concrete per module by `materialise`."""

    enum_name: str
    member: str

    def resolve(self, module: types.ModuleType) -> object:
        return getattr(module, self.enum_name)[self.member]


# ---------------------------------------------------------------------------------------------
# Generated inputs
# ---------------------------------------------------------------------------------------------


def _enum_members(rule: RuleFixture) -> list[EnumRef]:
    module = shared.original_module(rule)
    return [
        EnumRef(name, member)
        for name, value in vars(module).items()
        if isinstance(value, type) and issubclass(value, enum.Enum)
        for member in value.__members__
    ]


def _literal(rule: RuleFixture, node: ast.expr) -> list[object]:
    """The recipe of one compared value, or nothing when it is not a plain literal or enum member."""
    if isinstance(node, ast.Attribute):
        code = compile(ast.Expression(node), "<value>", "eval")
        try:
            value = eval(code, vars(shared.original_module(rule)))
        except (NameError, AttributeError):
            return []
        return [EnumRef(type(value).__name__, value.name)] if isinstance(value, enum.Enum) else []
    try:
        value = ast.literal_eval(node)
    except (ValueError, TypeError, SyntaxError, MemoryError, RecursionError):
        return []
    if not isinstance(value, LITERAL_TYPES) or (isinstance(value, float) and math.isnan(value)):
        return []
    return [value]


@functools.lru_cache(maxsize=None)  # noqa: UP033 - runs on Python 3.8
def _chain_values(rule: RuleFixture, case: Case) -> tuple:
    heads = {
        node.lineno: node
        for node in ast.walk(shared.functions(rule)[case.name])
        if isinstance(node, ast.If) and node.lineno in case.chain_lines
    }
    found: dict = {}
    for line in case.chain_lines:
        for arm in shared.chain_nodes(heads[line], shared.fixture_lines(rule)):
            for compare in (n for n in ast.walk(arm.test) if isinstance(n, ast.Compare)):
                for operand in (compare.left, *compare.comparators):
                    collection = isinstance(operand, (ast.Tuple, ast.List, ast.Set))
                    for element in operand.elts if collection else [operand]:
                        for value in _literal(rule, element):
                            found.setdefault((type(value).__name__, repr(value)), value)
    return tuple(found.values())


def chain_values(rule: RuleFixture, case: Case) -> list[object]:
    """Recipes for every literal (or enum member) the case's chains compare, in source order,
    deduplicated. Bare names, `nan` and containers are left out."""
    return list(_chain_values(rule, case))


def values(rule: RuleFixture, case: Case | None = None) -> SearchStrategy:
    """One scalar recipe: the shared scalars and an `EnumRef` per member of each enum of the
    fixture, the `eq_int` / `eq_str` instances only for the `match` rule. With `case`, also (with
    high weight) every value of `chain_values` and, for the `match` rule, `eq_int` / `eq_str`
    wrappers of its ints and strs."""
    members = _enum_members(rule)
    extra = [st.sampled_from(members)] if members else []
    eq_subclasses = rule in _EQ_SUBCLASSES_KEEP_BEHAVIOUR
    base = shared.base_strategies(extra)
    if not eq_subclasses:
        base = base[:-2]
    literals = chain_values(rule, case) if case is not None else []
    if not literals:
        return st.one_of(*base)
    heavy = [st.sampled_from(literals)] * 3
    if eq_subclasses:
        modes = st.sampled_from(EQ_MODES)
        ints = [v for v in literals if type(v) is int]
        strs = [v for v in literals if type(v) is str]
        if ints:
            heavy.append(st.builds(eq_int, st.sampled_from(ints), modes, st.booleans()))
        if strs:
            heavy.append(st.builds(eq_str, st.sampled_from(strs), modes, st.booleans()))
    return st.one_of(*base, *heavy)


def arguments_for(rule: RuleFixture, case: Case) -> SearchStrategy[tuple]:
    """One recipe per param of `case`, shaped by how the function uses it (see the shared
    `arguments_for`), built from `values(rule, case)`."""
    return shared.arguments_for(rule, case, values(rule, case))
