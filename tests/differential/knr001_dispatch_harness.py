"""Differential harness for KNR001's dict dispatch fix (targets Python 3.8 and 3.9).

A binding of `differential_harness` to `KNR001_py39.py`, run with `--target-version py39`, where
the fix is `Unsafe` and rewrites a chain into `{...}.get(subject, lambda: ...)()`. Only what that
fix needs on top of the shared code: input values a dict lookup treats like the `==` chain (hashable,
`__hash__` agreeing with `__eq__`: no `eq_int` / `eq_str` subclasses), the literals a chain
compares, and helpers to fix and import a source text.

Written for Python 3.8 and later: no `match`, no `X | Y` at runtime, no `functools.cache`.
"""

from __future__ import annotations

import ast
import enum
import functools
import math
import types
from dataclasses import dataclass
from pathlib import Path

import differential_harness as shared
from differential_harness import REPO_ROOT, Case, Outcome, run
from hypothesis import strategies as st
from hypothesis.strategies import SearchStrategy

__all__ = [
    "FIXTURE",
    "RULE",
    "Case",
    "EnumRef",
    "Outcome",
    "arguments_for",
    "chain_values",
    "diagnostic_lines",
    "diagnostics",
    "expect_cases",
    "fix_lines",
    "fixable_cases",
    "fixed_module",
    "fixed_path",
    "fixed_source",
    "function_source",
    "knar_fix",
    "module_from_source",
    "original_module",
    "run",
    "shaped_arguments",
    "values",
]

RULE = shared.RuleFixture(
    "KNR001",
    REPO_ROOT / "resources/test/fixtures/KNR001_py39.py",
    "knr001_dispatch",
    knar_args=("--target-version", "py39"),
)
FIXTURE: Path = RULE.fixture

if not FIXTURE.is_file():
    raise FileNotFoundError(f"the dispatch fixture {FIXTURE} does not exist yet")

LITERAL_TYPES = (int, float, str, bytes, bool, type(None))


@dataclass(frozen=True)
class EnumRef(shared.Recipe):
    """Recipe for `module.<enum_name>[member]`, made concrete per module by `materialise`."""

    enum_name: str
    member: str

    def resolve(self, module: types.ModuleType) -> object:
        return getattr(module, self.enum_name)[self.member]


# ---------------------------------------------------------------------------------------------
# The fixture, parsed and run
# ---------------------------------------------------------------------------------------------


def expect_cases() -> list[Case]:
    """Every top-level function holding a `# expect: KNR001`, in file order."""
    return shared.expect_cases(RULE)


def fixable_cases() -> list[Case]:
    """The `expect_cases()` whose source differs after `--fix --unsafe-fixes --target-version
    py39`."""
    return shared.fixable_cases(RULE, unsafe=True)


def fixed_source() -> str:
    """The fixture after `knar check --fix --unsafe-fixes --target-version py39`."""
    return shared.fixed_source(RULE, unsafe=True)


def fixed_path() -> Path:
    return shared.fixed_path(RULE, True)


def function_source(text: str, name: str) -> str:
    """Source of the top-level function `name` of the module text `text`."""
    return ast.get_source_segment(text, shared.function_nodes(text, False)[name])


def diagnostics() -> tuple[dict, ...]:
    """The KNR001 diagnostics of `knar check --output-format json --target-version py39`."""
    return shared.diagnostics(RULE)


def diagnostic_lines() -> frozenset[int]:
    return shared.diagnostic_lines(RULE)


def fix_lines(applicability: str) -> frozenset[int]:
    """Rows whose `fix.applicability` is `"safe"` or `"unsafe"`."""
    return shared.fix_lines(RULE, applicability)


def original_module() -> types.ModuleType:
    """The fixture copy, imported as `knr001_dispatch_original`."""
    return shared.original_module(RULE)


def fixed_module() -> types.ModuleType:
    """The unsafe-fixed copy, imported as `knr001_dispatch_unsafe_fixed`."""
    return shared.fixed_module(RULE, unsafe=True)


def knar_fix(source: str, unsafe: bool = True) -> str:
    """`source` after `knar check --fix [--unsafe-fixes] --target-version py39`, on a temp copy."""
    copy = shared.write_copy(RULE, "inline", source)
    shared.fix_file(RULE, copy, unsafe)
    return copy.read_text(encoding="utf-8")


def module_from_source(source: str, name: str) -> types.ModuleType:
    """Import the module text `source` as module `name`."""
    return shared.module_from_source(RULE, source, name)


# ---------------------------------------------------------------------------------------------
# Generated inputs
# ---------------------------------------------------------------------------------------------


def _enum_names() -> list[str]:
    return [
        name
        for name, value in vars(original_module()).items()
        if isinstance(value, type) and issubclass(value, enum.Enum)
    ]


def _literal(node: ast.expr) -> list[object]:
    """The recipe of one compared value, or nothing when it is not a plain literal or enum member."""
    if isinstance(node, ast.Attribute):
        code = compile(ast.Expression(node), "<key>", "eval")
        try:
            value = eval(code, vars(original_module()))
        except (NameError, AttributeError):
            return []
        if isinstance(value, enum.Enum):
            return [EnumRef(type(value).__name__, value.name)]
        return []
    try:
        value = ast.literal_eval(node)
    except (ValueError, TypeError, SyntaxError, MemoryError, RecursionError):
        return []
    if not isinstance(value, LITERAL_TYPES) or (isinstance(value, float) and math.isnan(value)):
        return []
    return [value]


@functools.lru_cache(maxsize=None)  # noqa: UP033
def _chain_values(case: Case) -> tuple:
    heads = {
        node.lineno: node
        for node in ast.walk(shared.functions(RULE)[case.name])
        if isinstance(node, ast.If) and node.lineno in case.chain_lines
    }
    found: dict = {}
    for line in case.chain_lines:
        for arm in shared.chain_nodes(heads[line], shared.fixture_lines(RULE)):
            for compare in (n for n in ast.walk(arm.test) if isinstance(n, ast.Compare)):
                for operand in (compare.left, *compare.comparators):
                    collection = isinstance(operand, (ast.Tuple, ast.List, ast.Set))
                    for element in operand.elts if collection else [operand]:
                        for value in _literal(element):
                            found.setdefault((type(value).__name__, repr(value)), value)
    return tuple(found.values())


def chain_values(case: Case) -> list[object]:
    """Recipes for every plain literal (or enum member) the case's chains compare, in source
    order, deduplicated. Bare names, `nan` and containers are left out."""
    return list(_chain_values(case))


def values(case: Case | None = None) -> SearchStrategy:
    """One scalar recipe whose hash agrees with its equality: ints, bools, floats (with `nan`,
    `-0.0`, `inf`), text, bytes, `None`, an `EnumRef` for each member of each enum of the fixture.
    No `eq_int` / `eq_str`. With `case`, also (with high weight) every value of `chain_values`.
    """
    members = [
        EnumRef(name, member)
        for name in _enum_names()
        for member in getattr(original_module(), name).__members__
    ]
    special_floats = [float("nan"), -0.0, 0.0, float("inf"), float("-inf"), 1.5, -2.5]
    base = [
        st.integers(),
        st.booleans(),
        st.floats(),
        st.sampled_from(special_floats),
        st.text(max_size=3),
        st.binary(max_size=3),
        st.none(),
    ]
    if members:
        base.append(st.sampled_from(members))
    literals = chain_values(case) if case is not None else []
    if literals:
        base += [st.sampled_from(literals)] * 3
    return st.one_of(*base)


def arguments_for(case: Case) -> SearchStrategy[tuple]:
    """One recipe per param of `case`, shaped by how the function uses it (see the shared
    `arguments_for`), built from `values(case)`."""
    return shared.arguments_for(RULE, case, values(case))


def shaped_arguments(case: Case, *leaves: object) -> tuple:
    """The arguments `arguments_for(case)` would build, with one given leaf recipe per param."""
    return shared.shaped_arguments(RULE, case, *leaves)
