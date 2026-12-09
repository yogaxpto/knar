"""Differential harness for KNR001: runs each fixture function before and after `knar check --fix`.

All loaders are cached for the session (`functools.cache`). knar runs on copies in a
`tempfile.mkdtemp` directory, never on the fixture itself.
"""

from __future__ import annotations

import ast
import atexit
import enum
import functools
import importlib.util
import io
import json
import re
import shutil
import sys
import tempfile
import types
from collections import Counter
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from pathlib import Path

from hypothesis import strategies as st
from hypothesis.strategies import SearchStrategy
from knar_cli import run_knar

REPO_ROOT: Path = Path(__file__).resolve().parents[2]
FIXTURE: Path = REPO_ROOT / "resources/test/fixtures/KNR001.py"

EQ_MODES = ("always", "never", "inverted", "base")
_EXPECT_MARKER = re.compile(r"^\s*# expect: KNR001\s*$")
_ANY_MARKER = re.compile(r"^\s*# (?:expect: KNR001|ok:.*)$")


@dataclass(frozen=True)
class Case:
    """One top-level fixture function.

    `chain_lines` are the 1-based lines of the `if` below each `# expect: KNR001` marker in that
    function (for `case_for` of an `# ok` function: below each `# ok:` marker).
    """

    name: str
    params: tuple[str, ...]
    chain_lines: tuple[int, ...]


@dataclass(frozen=True)
class EnumRef:
    """Recipe for `module.Color[member]`, made concrete per module by `materialise`."""

    member: str


@dataclass(frozen=True)
class Outcome:
    """What one call did: `returned` (canonical text of the return value, None when it raised),
    `raised` ((exception type qualname, canonical args), None when it returned) and `calls`
    (canonical form of `module.CALLS` after the call)."""

    returned: str | None
    raised: tuple[str, str] | None
    calls: str


# ---------------------------------------------------------------------------------------------
# The fixture, parsed
# ---------------------------------------------------------------------------------------------


@functools.cache
def _fixture_text() -> str:
    return FIXTURE.read_text(encoding="utf-8")


@functools.cache
def _fixture_lines() -> tuple[str, ...]:
    # Numbered as Python and `ast` number them: `str.splitlines` also breaks at `\x0c`, `\x85`
    # and other separators, universal newlines only at `\n`, `\r\n` and `\r`.
    lines = io.StringIO(_fixture_text(), newline=None)
    return tuple(line.removesuffix("\n") for line in lines)


@functools.cache
def _functions() -> dict[str, ast.FunctionDef]:
    tree = ast.parse(_fixture_text())
    return {node.name: node for node in tree.body if isinstance(node, ast.FunctionDef)}


def _marked_chain_lines(function: ast.FunctionDef, marker: re.Pattern[str]) -> tuple[int, ...]:
    lines = _fixture_lines()
    chain_lines = []
    for number in range(function.lineno, function.end_lineno + 1):
        if marker.match(lines[number - 1]):
            below = lines[number]
            if not below.lstrip().startswith("if "):
                raise ValueError(
                    f"{function.name}: the line below the marker at {number} is {below!r}"
                )
            chain_lines.append(number + 1)
    return tuple(chain_lines)


def _case(function: ast.FunctionDef, marker: re.Pattern[str]) -> Case:
    arguments = function.args
    params = tuple(arg.arg for arg in (*arguments.posonlyargs, *arguments.args))
    return Case(function.name, params, _marked_chain_lines(function, marker))


@functools.cache
def _expect_cases() -> tuple[Case, ...]:
    cases = (_case(function, _EXPECT_MARKER) for function in _functions().values())
    return tuple(case for case in cases if case.chain_lines)


def expect_cases() -> list[Case]:
    """Every top-level function holding at least one `# expect: KNR001`, in file order."""
    return list(_expect_cases())


def case_for(name: str) -> Case:
    """The `Case` of any top-level fixture function, `# ok` ones included.

    `chain_lines` are the lines of the `if` statements below each `# expect: KNR001` or
    `# ok: <reason>` marker of that function. Raises `KeyError` for an unknown name.
    """
    return _case(_functions()[name], _ANY_MARKER)


# ---------------------------------------------------------------------------------------------
# Running knar on copies of the fixture
# ---------------------------------------------------------------------------------------------


@functools.cache
def _workdir() -> Path:
    path = Path(tempfile.mkdtemp(prefix="knr001-harness-"))
    atexit.register(shutil.rmtree, path, ignore_errors=True)
    return path


def _fixture_copy(label: str) -> Path:
    directory = _workdir() / label
    directory.mkdir()
    copy = directory / "KNR001.py"
    shutil.copyfile(FIXTURE, copy)
    return copy


@functools.cache
def _fixed_path() -> Path:
    copy = _fixture_copy("fixed")
    result = run_knar("check", "--fix", copy.name, cwd=copy.parent)
    if result.returncode == 2 or "error:" in result.stderr:
        raise AssertionError(
            f"knar check --fix failed (exit {result.returncode}):\n{result.stderr}{result.stdout}"
        )
    return copy


def fixed_source() -> str:
    """Text of a fixture copy after `knar check --fix`.

    Raises `AssertionError` when knar exits with 2 or stderr contains `error:`.
    """
    return _fixed_path().read_text(encoding="utf-8")


@functools.cache
def _fixed_functions() -> dict[str, str]:
    text = fixed_source()
    return {
        node.name: ast.get_source_segment(text, node)
        for node in ast.parse(text).body
        if isinstance(node, ast.FunctionDef)
    }


@functools.cache
def _fixable_cases() -> tuple[Case, ...]:
    fixed = _fixed_functions()
    text = _fixture_text()
    return tuple(
        case
        for case in _expect_cases()
        if ast.get_source_segment(text, _functions()[case.name]) != fixed[case.name]
    )


def fixable_cases() -> list[Case]:
    """The `expect_cases()` whose function source (`ast.get_source_segment`) differs in
    `fixed_source()`, in file order."""
    return list(_fixable_cases())


@functools.cache
def _diagnostics() -> tuple[dict, ...]:
    copy = _fixture_copy("json")
    result = run_knar("check", "--output-format", "json", copy.name, cwd=copy.parent)
    if result.returncode not in (0, 1):
        raise AssertionError(f"knar check failed (exit {result.returncode}):\n{result.stderr}")
    return tuple(d for d in json.loads(result.stdout) if d["code"] == "KNR001")


def safe_fix_lines() -> frozenset[int]:
    """`location.row` of every KNR001 diagnostic whose `fix.applicability` is `"safe"`, from
    `knar check --output-format json` on a fixture copy."""
    return frozenset(
        d["location"]["row"]
        for d in _diagnostics()
        if d.get("fix") and d["fix"]["applicability"] == "safe"
    )


def diagnostic_lines() -> frozenset[int]:
    """`location.row` of every KNR001 diagnostic in that json."""
    return frozenset(d["location"]["row"] for d in _diagnostics())


def _import_from(path: Path, name: str) -> types.ModuleType:
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


@functools.cache
def original_module() -> types.ModuleType:
    """The fixture copy, imported under the module name `knr001_original`."""
    return _import_from(_fixture_copy("original"), "knr001_original")


@functools.cache
def fixed_module() -> types.ModuleType:
    """The fixed copy, imported under the module name `knr001_fixed`."""
    return _import_from(_fixed_path(), "knr001_fixed")


# ---------------------------------------------------------------------------------------------
# Subjects that override `__eq__`
# ---------------------------------------------------------------------------------------------


@functools.cache
def _eq_class(base: type, mode: str, hashable: bool) -> type:
    if mode not in EQ_MODES:
        raise ValueError(f"unknown mode {mode!r}, expected one of {EQ_MODES}")

    def __eq__(self, other):
        if mode == "always":
            return True
        if mode == "never":
            return False
        # The base equality is the one of the plain value, answered for every `other` (an int
        # subclass answers 1.5 too, where `int.__eq__` alone would say NotImplemented).
        answer = base(self) == other
        return answer if mode == "base" else not answer

    def __repr__(self):
        return f"eq_{base.__name__}({base.__repr__(self)}, {mode!r}, hashable={hashable})"

    name = f"Eq{base.__name__.capitalize()}_{mode}_{'hashable' if hashable else 'unhashable'}"
    namespace = {
        "__eq__": __eq__,
        "__repr__": __repr__,
        "__hash__": base.__hash__ if hashable else None,
        "__module__": __name__,
    }
    return type(name, (base,), namespace)


def eq_int(value: int, mode: str, hashable: bool) -> int:
    """An instance of an `int` subclass overriding `__eq__`.

    `mode`: "always" (True), "never" (False), "inverted" (not the base equality), "base" (base
    equality). `hashable=False` leaves `__hash__ = None` (what Python does when only `__eq__` is
    overridden), `True` keeps the base hash. Classes are created once per (base, mode, hashable)
    and reused; `repr` shows base, mode, hashable and value.
    """
    return _eq_class(int, mode, hashable)(value)


def eq_str(value: str, mode: str, hashable: bool) -> str:
    """Like `eq_int`, for a `str` subclass."""
    return _eq_class(str, mode, hashable)(value)


# ---------------------------------------------------------------------------------------------
# Generated inputs
# ---------------------------------------------------------------------------------------------


def _chain_nodes(head: ast.If) -> list[ast.If]:
    """The `if` and each `elif` of a chain (an `else` holding an `if` is not one)."""
    lines = _fixture_lines()
    nodes = [head]
    node = head
    while (
        len(node.orelse) == 1
        and isinstance(node.orelse[0], ast.If)
        and lines[node.orelse[0].lineno - 1].lstrip().startswith("elif")
    ):
        node = node.orelse[0]
        nodes.append(node)
    return nodes


def _literal(node: ast.expr) -> list[object]:
    """The recipe of one compared value, or nothing when it is not a literal."""
    if isinstance(node, ast.Attribute):
        try:
            value = eval(ast.unparse(node), vars(original_module()))
        except (NameError, AttributeError):
            return []
        color = original_module().Color
        return [EnumRef(value.name)] if isinstance(value, color) else []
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
    member of the fixture's `Color` becomes an `EnumRef`. Bare names are not literals and are left
    out.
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
        for arm in _chain_nodes(heads[line]):
            for compare in (n for n in ast.walk(arm.test) if isinstance(n, ast.Compare)):
                for operand in (compare.left, *compare.comparators):
                    collection = isinstance(operand, ast.Tuple | ast.List | ast.Set)
                    for element in operand.elts if collection else [operand]:
                        for value in _literal(element):
                            found.setdefault((type(value).__name__, repr(value)), value)
    return tuple(found.values())


def _base_values() -> SearchStrategy:
    members = [EnumRef(name) for name in original_module().Color.__members__]
    special_floats = [float("nan"), -0.0, 0.0, float("inf"), float("-inf"), 1.5, -2.5]
    modes = st.sampled_from(EQ_MODES)
    # `.map(int)` / `.map(str)`: without them hypothesis takes an `eq_int` / `eq_str` it finds for
    # a plain integers() / text() draw and fails to replay it (FlakyStrategyDefinition).
    return st.one_of(
        st.integers().map(int),
        st.booleans(),
        st.floats(),
        st.sampled_from(special_floats),
        st.text(max_size=3).map(str),
        st.binary(max_size=3),
        st.none(),
        st.sampled_from(members),
        st.builds(eq_int, st.integers(), modes, st.booleans()),
        st.builds(eq_str, st.text(max_size=3), modes, st.booleans()),
    )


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


# A shape says how a param is read: ("plain",), ("list",) for the iterable of a `for`, or
# ("namespace", tree) for attribute chains, `tree` mapping each attribute to a subtree, a leaf
# being None.
Shape = tuple


@functools.cache
def _shapes(case: Case) -> tuple[Shape, ...]:
    function = _functions()[case.name]
    parents = {
        child: parent for parent in ast.walk(function) for child in ast.iter_child_nodes(parent)
    }
    shapes = []
    for param in case.params:
        iterates = False
        plain = False
        chains: list[tuple[str, ...]] = []
        for name in ast.walk(function):
            if not (isinstance(name, ast.Name) and name.id == param):
                continue
            parent = parents[name]
            if isinstance(parent, ast.For) and parent.iter is name:
                iterates = True
            elif isinstance(parent, ast.Attribute) and parent.value is name:
                outer, path = parent, [parent.attr]
                while isinstance(parents[outer], ast.Attribute) and parents[outer].value is outer:
                    outer = parents[outer]
                    path.append(outer.attr)
                if isinstance(parents[outer], ast.Call) and parents[outer].func is outer:
                    raise ValueError(f"{case.name}: {param} is used through a method call")
                chains.append(tuple(path))
            elif (isinstance(parent, ast.Subscript) and parent.value is name) or (
                isinstance(parent, ast.Call) and parent.func is name
            ):
                raise ValueError(f"{case.name}: {param} is subscripted or called")
            elif isinstance(name.ctx, ast.Load):
                plain = True
        if iterates:
            if chains:
                raise ValueError(f"{case.name}: {param} is iterated and read through attributes")
            shapes.append(("list",))
        elif chains:
            if plain:
                raise ValueError(f"{case.name}: {param} is read through attributes and bare")
            tree: dict = {}
            for path in chains:
                node = tree
                for position, attribute in enumerate(path):
                    is_leaf = position == len(path) - 1
                    if attribute in node and (node[attribute] is None) != is_leaf:
                        raise ValueError(f"{case.name}: {param}.{attribute} is a leaf and a prefix")
                    if is_leaf:
                        node[attribute] = None
                    else:
                        node = node.setdefault(attribute, {})
            shapes.append(("namespace", tree))
        else:
            shapes.append(("plain",))
    return tuple(shapes)


def _namespace_strategy(tree: dict, leaf: SearchStrategy) -> SearchStrategy:
    fields = {
        attribute: leaf if sub is None else _namespace_strategy(sub, leaf)
        for attribute, sub in tree.items()
    }
    return st.fixed_dictionaries(fields).map(lambda d: types.SimpleNamespace(**d))


def _namespace_value(tree: dict, leaf: object) -> types.SimpleNamespace:
    return types.SimpleNamespace(
        **{
            attribute: leaf if sub is None else _namespace_value(sub, leaf)
            for attribute, sub in tree.items()
        }
    )


def arguments_for(case: Case) -> SearchStrategy[tuple]:
    """One recipe per param of `case`, shaped by how the function uses it.

    A param that is the iterable of a `for` -> a list of `values(case)`; a param read through
    attribute chains (`obj.kind`, `obj.left.kind`) -> nested `types.SimpleNamespace` carrying
    `values(case)` at each chain's leaf; otherwise `values(case)`. A param shape it cannot derive
    raises `ValueError` (never a silent skip).
    """
    leaf = values(case)
    strategies = []
    for shape in _shapes(case):
        if shape[0] == "list":
            strategies.append(st.lists(leaf, max_size=4))
        elif shape[0] == "namespace":
            strategies.append(_namespace_strategy(shape[1], leaf))
        else:
            strategies.append(leaf)
    return st.tuples(*strategies)


def shaped_arguments(case: Case, *leaves: object) -> tuple:
    """The arguments `arguments_for(case)` would build, with one given leaf recipe per param.

    `leaves[i]` goes where param `i` is read: itself for a plain param, the only element of a
    list for a `for` iterable, the leaf of each attribute chain for a namespace param. The number
    of leaves must equal `len(case.params)`.
    """
    if len(leaves) != len(case.params):
        raise ValueError(f"{case.name} takes {len(case.params)} leaves, got {len(leaves)}")
    arguments = []
    for shape, leaf in zip(_shapes(case), leaves, strict=True):
        if shape[0] == "list":
            arguments.append([leaf])
        elif shape[0] == "namespace":
            arguments.append(_namespace_value(shape[1], leaf))
        else:
            arguments.append(leaf)
    return tuple(arguments)


def materialise(recipe: object, module: types.ModuleType) -> object:
    """Resolve `EnumRef` to the module's own `Color` member, recursively through lists and
    namespaces. Every other value is passed on as the same object."""
    if isinstance(recipe, EnumRef):
        return module.Color[recipe.member]
    if isinstance(recipe, list):
        return [materialise(item, module) for item in recipe]
    if isinstance(recipe, types.SimpleNamespace):
        return types.SimpleNamespace(
            **{key: materialise(item, module) for key, item in vars(recipe).items()}
        )
    return recipe


# ---------------------------------------------------------------------------------------------
# Running and comparing
# ---------------------------------------------------------------------------------------------


def canonical(value: object) -> str:
    """Deterministic text, equal across the two modules for equal behaviour: enum members as
    `Color.RED`, floats by `repr` (so `nan` and `-0.0` stay distinct from `0.0`), containers
    recursively, everything else `repr`."""
    if isinstance(value, enum.Enum):
        return f"{type(value).__name__}.{value.name}"
    if isinstance(value, list):
        return "[" + ", ".join(canonical(item) for item in value) + "]"
    if isinstance(value, tuple):
        inner = ", ".join(canonical(item) for item in value)
        return f"({inner},)" if len(value) == 1 else f"({inner})"
    if isinstance(value, set | frozenset):
        return "{" + ", ".join(sorted(canonical(item) for item in value)) + "}"
    if isinstance(value, dict):
        items = ", ".join(f"{canonical(key)}: {canonical(item)}" for key, item in value.items())
        return "{" + items + "}"
    if isinstance(value, types.SimpleNamespace):
        items = ", ".join(f"{key}={canonical(item)}" for key, item in vars(value).items())
        return f"namespace({items})"
    return repr(value)


def run(module: types.ModuleType, name: str, args: Sequence[object]) -> Outcome:
    """Clear `module.CALLS`, materialise `args`, call `module.<name>(*args)`, capture the return
    value or the exception, then `module.CALLS`."""
    return run_function(getattr(module, name), module, args)


def run_function(func: Callable, module: types.ModuleType, args: Sequence[object]) -> Outcome:
    """Like `run`, for a function object whose globals are `module`'s."""
    module.CALLS.clear()
    concrete = [materialise(arg, module) for arg in args]
    returned: str | None = None
    raised: tuple[str, str] | None = None
    try:
        returned = canonical(func(*concrete))
    except Exception as error:  # noqa: BLE001 - whatever the function raises is its outcome
        raised = (type(error).__qualname__, canonical(error.args))
    return Outcome(returned, raised, canonical(module.CALLS))


# ---------------------------------------------------------------------------------------------
# The mechanical conversion, bail-outs ignored
# ---------------------------------------------------------------------------------------------


def _find_chain(function: ast.FunctionDef) -> tuple[list[ast.stmt], int]:
    """The statement list and index of the first `if`: the shallowest one, the first in source
    order among those (the `elif` of a chain sits deeper than its head)."""
    for node in ast.walk(function):
        for field in ("body", "orelse", "finalbody"):
            statements = getattr(node, field, None)
            if isinstance(statements, list):
                for index, statement in enumerate(statements):
                    if isinstance(statement, ast.If):
                        return statements, index
    raise ValueError(f"{function.name} has no `if`")


def _alternatives(patterns: list[ast.pattern]) -> ast.pattern:
    if not patterns:
        raise ValueError("an empty collection has no pattern")
    return patterns[0] if len(patterns) == 1 else ast.MatchOr(patterns=patterns)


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
        return _alternatives([_test_pattern(value, subject) for value in test.values])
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
            return _alternatives([_value_pattern(element) for element in right.elts])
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


def naive_match_source(name: str) -> str:
    """Source of fixture function `name` (any function, `# ok` ones included) with its first
    top-level `if` chain rewritten mechanically into `match`, ignoring every bail-out.

    `x == V` / `V == x` / `x is V` -> `case V`, `x in (a, b)` (tuple, list or set) -> `case a | b`,
    `or` -> `|`, `else` -> `case _:`. Built with `ast` + `ast.unparse` (formatting not kept).
    """
    module = ast.parse(_fixture_text())
    function = next(
        node for node in module.body if isinstance(node, ast.FunctionDef) and node.name == name
    )
    statements, index = _find_chain(function)
    arms = _chain_nodes(statements[index])
    subject = _subject_of([arm.test for arm in arms])
    subject_text = ast.unparse(subject)
    cases = [
        ast.match_case(pattern=_test_pattern(arm.test, subject_text), guard=None, body=arm.body)
        for arm in arms
    ]
    default = arms[-1].orelse
    if default:
        cases.append(ast.match_case(pattern=ast.MatchAs(pattern=None, name=None), body=default))
    statements[index] = ast.Match(subject=subject, cases=cases)
    ast.fix_missing_locations(function)
    return ast.unparse(function)


def naive_function(name: str) -> Callable:
    """Compile `naive_match_source(name)` and exec it in a namespace whose globals are a copy of
    `original_module().__dict__`, so `CALLS`, `Color` and `LIMIT` resolve and `run_function` works.
    A `SyntaxError` from the naive source propagates."""
    code = compile(naive_match_source(name), f"<naive {name}>", "exec")
    namespace = dict(vars(original_module()))
    exec(code, namespace)  # noqa: S102 - the source is made from the repository's own fixture
    return namespace[name]
