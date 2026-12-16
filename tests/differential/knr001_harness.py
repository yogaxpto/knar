"""Differential harness for KNR001: runs each fixture function before and after `knar check --fix`.

A thin binding of `differential_harness` to the KNR001 fixture, plus what only KNR001 needs: the
`Color` enum recipes, the compared literals of a chain and the `==` / `in` mechanical match.

All loaders are cached for the session (`functools.cache`). knar runs on copies in a
`tempfile.mkdtemp` directory, never on the fixture itself.
"""

from __future__ import annotations

import ast
import functools
import types
from collections import Counter
from collections.abc import Callable
from dataclasses import dataclass

import differential_harness as shared
from differential_harness import (
    EQ_MODES,
    REPO_ROOT,
    Case,
    Outcome,
    Shape,
    canonical,
    eq_int,
    eq_str,
    materialise,
    run,
    run_function,
)
from hypothesis import strategies as st
from hypothesis.strategies import SearchStrategy

__all__ = [
    "EQ_MODES",
    "FIXTURE",
    "REPO_ROOT",
    "RULE",
    "Case",
    "EnumRef",
    "Outcome",
    "Shape",
    "arguments_for",
    "canonical",
    "case_for",
    "chain_values",
    "diagnostic_lines",
    "eq_int",
    "eq_str",
    "expect_cases",
    "fix_lines",
    "fixable_cases",
    "fixed_module",
    "fixed_source",
    "knar_diagnostics",
    "knar_fix",
    "materialise",
    "module_from_source",
    "naive_function",
    "naive_match_source",
    "original_module",
    "run",
    "run_function",
    "safe_fix_lines",
    "shaped_arguments",
    "unsafe_fix_lines",
    "values",
]

RULE = shared.RuleFixture("KNR001", REPO_ROOT / "resources/test/fixtures/KNR001.py", "knr001")
FIXTURE = RULE.fixture


@dataclass(frozen=True)
class EnumRef(shared.Recipe):
    """Recipe for `module.Color[member]`, made concrete per module by `materialise`."""

    member: str

    def resolve(self, module: types.ModuleType) -> object:
        return module.Color[self.member]


# ---------------------------------------------------------------------------------------------
# The fixture, parsed and run
# ---------------------------------------------------------------------------------------------


def _fixture_text() -> str:
    return shared.fixture_text(RULE)


def _fixture_lines() -> tuple[str, ...]:
    return shared.fixture_lines(RULE)


def _functions() -> dict[str, ast.FunctionDef]:
    return shared.functions(RULE)


def expect_cases() -> list[Case]:
    """Every top-level function holding at least one `# expect: KNR001`, in file order."""
    return shared.expect_cases(RULE)


def case_for(name: str) -> Case:
    """The `Case` of any top-level fixture function, `# ok` ones included.

    `chain_lines` are the lines of the `if` statements below each `# expect: KNR001` or
    `# ok: <reason>` marker of that function. Raises `KeyError` for an unknown name.
    """
    return shared.case_for(RULE, name)


def fixed_source(unsafe: bool = False) -> str:
    """Text of a fixture copy after `knar check --fix` (`--unsafe-fixes` with `unsafe`).

    Raises `AssertionError` when knar exits with 2 or stderr contains `error:`.
    """
    return shared.fixed_source(RULE, unsafe)


def fixable_cases(unsafe: bool = False) -> list[Case]:
    """The `expect_cases()` whose function source (`ast.get_source_segment`) differs in
    `fixed_source(unsafe)`, in file order."""
    return shared.fixable_cases(RULE, unsafe)


def safe_fix_lines() -> frozenset[int]:
    """`location.row` of every KNR001 diagnostic whose `fix.applicability` is `"safe"`, from
    `knar check --output-format json` on a fixture copy."""
    return shared.fix_lines(RULE, "safe")


def unsafe_fix_lines() -> frozenset[int]:
    """`location.row` of every KNR001 diagnostic whose `fix.applicability` is `"unsafe"`."""
    return shared.fix_lines(RULE, "unsafe")


def fix_lines(applicability: str) -> frozenset[int]:
    """Rows whose `fix.applicability` is `"safe"`, `"unsafe"` or `"display-only"`."""
    return shared.fix_lines(RULE, applicability)


def diagnostic_lines() -> frozenset[int]:
    """`location.row` of every KNR001 diagnostic in that json."""
    return shared.diagnostic_lines(RULE)


def module_from_source(source: str, name: str) -> types.ModuleType:
    """Import the module text `source`, written to the harness temp dir, as module `name`."""
    return shared.module_from_source(RULE, source, name)


def knar_fix(source: str, unsafe: bool = False) -> str:
    """`source` after `knar check --fix [--unsafe-fixes]` on a temp copy."""
    copy = shared.write_copy(RULE, "inline", source)
    shared.fix_file(RULE, copy, unsafe)
    return copy.read_text(encoding="utf-8")


def knar_diagnostics(source: str) -> list[dict]:
    """The KNR001 json diagnostics of `knar check` on a temp copy of the module text `source`."""
    return list(shared.diagnostics_of(RULE, shared.write_copy(RULE, "inline", source)))


def original_module() -> types.ModuleType:
    """The fixture copy, imported under the module name `knr001_original`."""
    return shared.original_module(RULE)


def fixed_module(unsafe: bool = False) -> types.ModuleType:
    """The fixed copy, imported under the module name `knr001_fixed` (`knr001_unsafe_fixed` with
    `unsafe`, after `--unsafe-fixes`)."""
    return shared.fixed_module(RULE, unsafe)


# ---------------------------------------------------------------------------------------------
# Generated inputs
# ---------------------------------------------------------------------------------------------


def _literal(node: ast.expr) -> list[object]:
    """The recipe of one compared value, or nothing when it is not a literal."""
    if isinstance(node, ast.Attribute):
        try:
            value = eval(ast.unparse(node), vars(original_module()))
        except (NameError, AttributeError):
            return []
        color = original_module().Color
        return [EnumRef(value.name)] if isinstance(value, color) else []
    if isinstance(node, ast.NamedExpr):
        return _literal(node.value)
    if isinstance(node, ast.Name):
        # A module constant (`LIMIT`): the value a remainder arm of a partial chain compares.
        value = vars(original_module()).get(node.id)
        return [value] if type(value) in (int, float, str, bytes, bool) else []
    try:
        value = ast.literal_eval(node)
    except (ValueError, TypeError, SyntaxError, MemoryError, RecursionError):
        return []
    if isinstance(value, tuple | list | set | frozenset | dict):
        return []
    return [value]


def chain_values(case: Case) -> list[object]:
    """Recipes for every literal compared in the case's chains, in source order, deduplicated.

    Negative numbers included, `True`/`False`/`None` included, a dotted name that resolves to a
    member of the fixture's `Color` becomes an `EnumRef`. A bare name that is a module constant of
    an int, float, str, bytes or bool (`LIMIT`) is resolved to its value, so an arm that compares
    it (and that a `case` could not hold) is reached; the other bare names are left out.
    """
    return list(_chain_values(case))


@functools.cache
def _chain_values(case: Case) -> tuple[object, ...]:
    heads = {
        node.lineno: node
        for node in ast.walk(_functions()[case.name])
        if isinstance(node, ast.If) and node.lineno in case.chain_lines
    }
    found: dict[tuple[str, str], object] = {}
    for line in case.chain_lines:
        for arm in shared.chain_nodes(heads[line], _fixture_lines()):
            for compare in (n for n in ast.walk(arm.test) if isinstance(n, ast.Compare)):
                for operand in (compare.left, *compare.comparators):
                    collection = isinstance(operand, ast.Tuple | ast.List | ast.Set)
                    for element in operand.elts if collection else [operand]:
                        for value in _literal(element):
                            found.setdefault((type(value).__name__, repr(value)), value)
    return tuple(found.values())


def _base_values() -> SearchStrategy:
    members = [EnumRef(name) for name in original_module().Color.__members__]
    return st.one_of(*shared.base_strategies([st.sampled_from(members)]))


def values(case: Case | None = None) -> SearchStrategy:
    """One scalar recipe: ints, bools, floats (with `nan`, `-0.0`, `inf`), text, bytes, `None`,
    an `EnumRef` for each member, `eq_int` / `eq_str` instances.

    When `case` is given, also (with high weight) every value of `chain_values(case)` and
    `eq_int` / `eq_str` wrappers of the int and str ones.
    """
    base = _base_values()
    if case is None:
        return base
    literals = chain_values(case)
    if not literals:
        return base
    modes = st.sampled_from(EQ_MODES)
    ints = [v for v in literals if type(v) is int]
    strs = [v for v in literals if type(v) is str]
    heavy = [st.sampled_from(literals), st.sampled_from(literals)]
    if ints:
        heavy.append(st.builds(eq_int, st.sampled_from(ints), modes, st.booleans()))
    if strs:
        heavy.append(st.builds(eq_str, st.sampled_from(strs), modes, st.booleans()))
    return st.one_of(base, *heavy)


def arguments_for(case: Case) -> SearchStrategy[tuple]:
    """One recipe per param of `case`, shaped by how the function uses it.

    A param that is the iterable of a `for` -> a list of `values(case)`; a param read through
    attribute chains (`obj.kind`, `obj.left.kind`) -> nested `types.SimpleNamespace` carrying
    `values(case)` at each chain's leaf; otherwise `values(case)`. A param shape it cannot derive
    raises `ValueError` (never a silent skip).
    """
    return shared.arguments_for(RULE, case, values(case))


def shaped_arguments(case: Case, *leaves: object) -> tuple:
    """The arguments `arguments_for(case)` would build, with one given leaf recipe per param.

    `leaves[i]` goes where param `i` is read: itself for a plain param, the only element of a
    list for a `for` iterable, the leaf of each attribute chain for a namespace param. The number
    of leaves must equal `len(case.params)`.
    """
    return shared.shaped_arguments(RULE, case, *leaves)


# ---------------------------------------------------------------------------------------------
# The mechanical conversion, bail-outs ignored
# ---------------------------------------------------------------------------------------------


def _value_pattern(node: ast.expr) -> ast.pattern:
    if isinstance(node, ast.Constant) and (node.value is None or isinstance(node.value, bool)):
        return ast.MatchSingleton(value=node.value)
    if isinstance(node, ast.Name):
        return ast.MatchAs(pattern=None, name=node.id)
    if isinstance(node, ast.Constant | ast.UnaryOp | ast.Attribute):
        return ast.MatchValue(value=node)
    raise ValueError(f"no pattern for the value {ast.unparse(node)}")


def _test_pattern(test: ast.expr, subject: str) -> ast.pattern:
    if isinstance(test, ast.BoolOp) and isinstance(test.op, ast.Or):
        return shared.alternatives([_test_pattern(value, subject) for value in test.values])
    if isinstance(test, ast.Compare) and len(test.ops) == 1:
        operator, left, right = test.ops[0], test.left, test.comparators[0]
        if isinstance(operator, ast.Eq | ast.Is):
            if ast.unparse(left) == subject:
                return _value_pattern(right)
            if ast.unparse(right) == subject:
                return _value_pattern(left)
        if (
            isinstance(operator, ast.In)
            and ast.unparse(left) == subject
            and isinstance(right, ast.Tuple | ast.List | ast.Set)
        ):
            return shared.alternatives([_value_pattern(element) for element in right.elts])
    raise ValueError(f"no mechanical pattern for `{ast.unparse(test)}`")


def _subject_of(tests: list[ast.expr]) -> ast.expr:
    """The operand that every comparison of the chain has in common (the first one on a tie)."""
    operands: dict[str, ast.expr] = {}
    counts: Counter[str] = Counter()
    for test in tests:
        for compare in (n for n in ast.walk(test) if isinstance(n, ast.Compare)):
            candidates = [compare.left]
            if not isinstance(compare.ops[0], ast.In):
                candidates.append(compare.comparators[0])
            for candidate in candidates:
                text = ast.unparse(candidate)
                operands.setdefault(text, candidate)
                counts[text] += 1
    if not counts:
        raise ValueError("the chain compares nothing")
    return operands[counts.most_common(1)[0][0]]


def naive_match_source(name: str, source: str | None = None) -> str:
    """Source of function `name` (any function, `# ok` ones included) with its first
    top-level `if` chain rewritten mechanically into `match`, ignoring every bail-out.
    `source` is a whole module text, default the fixture.

    `x == V` / `V == x` / `x is V` -> `case V`, `x in (a, b)` (tuple, list or set) -> `case a | b`,
    `or` -> `|`, `else` -> `case _:`. Built with `ast` + `ast.unparse` (formatting not kept).
    """
    return shared.rewrite_first_chain(RULE, name, _subject_of, _test_pattern, source)


def naive_function(name: str, source: str | None = None) -> Callable:
    """Compile `naive_match_source(name, source)` and exec it in a namespace whose globals are a
    copy of `original_module().__dict__`, so `CALLS`, `Color` and `LIMIT` resolve and
    `run_function` works. With `source`, the module text is run in a fresh namespace first and
    the function is then redefined there. A `SyntaxError` from the naive source propagates."""
    function_source = naive_match_source(name, source)
    if source is None:
        return shared.compile_function(function_source, name, original_module())
    namespace = {"__name__": "knr001_naive"}
    exec(compile(source, "<naive module>", "exec"), namespace)  # noqa: S102 - test input
    exec(compile(function_source, f"<naive {name}>", "exec"), namespace)  # noqa: S102
    return namespace[name]
