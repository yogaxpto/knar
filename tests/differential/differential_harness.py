"""The rule-independent part of the differential harness.

A rule's harness (`knr001_harness`, `knr002_harness`) binds this module to one `RuleFixture`: the
rule code, its fixture file and a module-name prefix. Every loader takes that object first and is
cached per rule (`functools.lru_cache`, as `functools.cache` is 3.9+; `RuleFixture` is frozen, so
hashable). knar runs on copies in a `tempfile.mkdtemp` directory, never on the fixture itself. The
module imports on Python 3.8 and later, so the KNR001 dict dispatch tests can use it there.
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
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from pathlib import Path

from hypothesis import strategies as st
from hypothesis.strategies import SearchStrategy
from knar_cli import run_knar

REPO_ROOT: Path = Path(__file__).resolve().parents[2]
EQ_MODES = ("always", "never", "inverted", "base")


@dataclass(frozen=True)
class RuleFixture:
    """What a rule's harness binds the shared code to.

    `code`: the rule code, `"KNR001"`. `fixture`: the fixture file, markers `# expect: <code>` and
    `# ok: <reason>` on the line above a chain's `if`. `module_prefix`: `"knr001"`, giving the
    modules `knr001_original`, `knr001_fixed`, `knr001_unsafe_fixed` and the temp directory
    `knr001-harness-*`. `methods`: also list the methods of top-level classes as cases, named
    `"Class.method"`. `knar_args`: extra arguments of every knar run, e.g. `("--target-version",
    "py310")`. `config`: the text of a `knar.toml` written into the rule's temp directory, above
    every copy knar runs on, so every run of the rule reads it; empty writes none (knar's defaults).
    """

    code: str
    fixture: Path
    module_prefix: str
    methods: bool = False
    knar_args: tuple[str, ...] = ()
    config: str = ""

    @property
    def expect_marker(self) -> re.Pattern[str]:
        return re.compile(rf"^\s*# expect: {self.code}\s*$")

    @property
    def any_marker(self) -> re.Pattern[str]:
        return re.compile(rf"^\s*# (?:expect: {self.code}|ok:.*)$")


@dataclass(frozen=True)
class Case:
    """One top-level fixture function (or, when the rule lists methods, `"Class.method"`).

    `chain_lines` are the 1-based lines of the `if` below each `# expect: <code>` marker in that
    function (for `case_for` of an `# ok` function: below each `# ok:` marker). A method's
    `params` leave out `self`.
    """

    name: str
    params: tuple[str, ...]
    chain_lines: tuple[int, ...]


@dataclass(frozen=True)
class Outcome:
    """What one call did: `returned` (canonical text of the return value, None when it raised),
    `raised` ((exception type qualname, canonical args), None when it returned) and `calls`
    (canonical form of `module.CALLS` after the call, plus the side-effect log when one is given;
    empty when the module has no `CALLS`)."""

    returned: str | None
    raised: tuple[str, str] | None
    calls: str


class Recipe:
    """A value recipe that becomes concrete per module: `materialise` calls `resolve(module)`."""

    def resolve(self, module: types.ModuleType) -> object:
        raise NotImplementedError


# ---------------------------------------------------------------------------------------------
# The fixture, parsed
# ---------------------------------------------------------------------------------------------


@functools.lru_cache(maxsize=None)
def fixture_text(rule: RuleFixture) -> str:
    return rule.fixture.read_text(encoding="utf-8")


def source_lines(text: str) -> tuple[str, ...]:
    # Numbered as Python and `ast` number them: `str.splitlines` also breaks at `\x0c`, `\x85`
    # and other separators, universal newlines only at `\n`, `\r\n` and `\r`.
    lines = io.StringIO(text, newline=None)
    return tuple(line[:-1] if line.endswith("\n") else line for line in lines)


@functools.lru_cache(maxsize=None)
def fixture_lines(rule: RuleFixture) -> tuple[str, ...]:
    return source_lines(fixture_text(rule))


def function_nodes(text: str, methods: bool) -> dict[str, ast.FunctionDef]:
    """Top-level functions by name and, with `methods`, the methods of top-level classes by
    `"Class.method"`, in file order."""
    found: dict[str, ast.FunctionDef] = {}
    for node in ast.parse(text).body:
        if isinstance(node, ast.FunctionDef):
            found[node.name] = node
        elif methods and isinstance(node, ast.ClassDef):
            for member in node.body:
                if isinstance(member, ast.FunctionDef):
                    found[f"{node.name}.{member.name}"] = member
    return found


@functools.lru_cache(maxsize=None)
def functions(rule: RuleFixture) -> dict[str, ast.FunctionDef]:
    return function_nodes(fixture_text(rule), rule.methods)


def _marked_chain_lines(rule: RuleFixture, name: str, marker: re.Pattern[str]) -> tuple[int, ...]:
    function = functions(rule)[name]
    lines = fixture_lines(rule)
    chain_lines = []
    for number in range(function.lineno, function.end_lineno + 1):
        if marker.match(lines[number - 1]):
            below = lines[number]
            if not below.lstrip().startswith("if "):
                raise ValueError(f"{name}: the line below the marker at {number} is {below!r}")
            chain_lines.append(number + 1)
    return tuple(chain_lines)


def _case(rule: RuleFixture, name: str, marker: re.Pattern[str]) -> Case:
    arguments = functions(rule)[name].args
    params = tuple(arg.arg for arg in (*arguments.posonlyargs, *arguments.args))
    if "." in name:
        params = params[1:]
    return Case(name, params, _marked_chain_lines(rule, name, marker))


@functools.lru_cache(maxsize=None)
def _expect_cases(rule: RuleFixture) -> tuple[Case, ...]:
    cases = (_case(rule, name, rule.expect_marker) for name in functions(rule))
    return tuple(case for case in cases if case.chain_lines)


def expect_cases(rule: RuleFixture) -> list[Case]:
    """Every function holding at least one `# expect: <code>`, in file order."""
    return list(_expect_cases(rule))


def case_for(rule: RuleFixture, name: str) -> Case:
    """The `Case` of any fixture function, `# ok` ones included.

    `chain_lines` are the lines of the `if` statements below each `# expect: <code>` or
    `# ok: <reason>` marker of that function. Raises `KeyError` for an unknown name.
    """
    return _case(rule, name, rule.any_marker)


def ok_chain_lines(rule: RuleFixture) -> frozenset[int]:
    """The lines of the `if` below each `# ok: <reason>` marker of the rule's functions (and
    methods, when the rule lists them)."""
    marked = {line for name in functions(rule) for line in case_for(rule, name).chain_lines}
    expected = {line for case in _expect_cases(rule) for line in case.chain_lines}
    return frozenset(marked - expected)


def chain_arm_count(rule: RuleFixture, line: int) -> int:
    """The arms of the fixture chain whose `if` is on `line`: the `if`, each `elif` and a final
    `else`. Raises `KeyError` when no `if` starts on that line."""
    tree = ast.parse(fixture_text(rule))
    heads = {node.lineno: node for node in ast.walk(tree) if isinstance(node, ast.If)}
    if line not in heads:
        raise KeyError(f"no `if` on line {line} of {rule.fixture.name}")
    nodes = chain_nodes(heads[line], fixture_lines(rule))
    return len(nodes) + (1 if nodes[-1].orelse else 0)


# ---------------------------------------------------------------------------------------------
# Running knar on copies of the fixture
# ---------------------------------------------------------------------------------------------


@functools.lru_cache(maxsize=None)
def workdir(rule: RuleFixture) -> Path:
    """The rule's temp directory, holding its `knar.toml` when `rule.config` is set."""
    path = Path(tempfile.mkdtemp(prefix=f"{rule.module_prefix}-harness-"))
    atexit.register(shutil.rmtree, path, ignore_errors=True)
    if rule.config:
        (path / "knar.toml").write_text(rule.config, encoding="utf-8")
    return path


def write_copy(rule: RuleFixture, label: str, source: str | None = None) -> Path:
    """A new file in a new directory of the rule's temp dir: the fixture, or the given module
    text, under the fixture's own file name."""
    directory = Path(tempfile.mkdtemp(prefix=f"{label}-", dir=workdir(rule)))
    copy = directory / rule.fixture.name
    if source is None:
        shutil.copyfile(rule.fixture, copy)
    else:
        copy.write_text(source, encoding="utf-8")
    return copy


def fix_file(rule: RuleFixture, copy: Path, unsafe: bool = False) -> None:
    """`knar check --fix [--unsafe-fixes] <knar_args>` on `copy`, in place. Raises
    `AssertionError` when knar exits with 2 or stderr contains `error:`."""
    flags = ["--fix", *(["--unsafe-fixes"] if unsafe else [])]
    result = run_knar("check", *flags, *rule.knar_args, copy.name, cwd=copy.parent)
    if result.returncode == 2 or "error:" in result.stderr:
        raise AssertionError(
            f"knar check --fix failed (exit {result.returncode}):\n{result.stderr}{result.stdout}"
        )


def diagnostics_of(rule: RuleFixture, copy: Path) -> tuple[dict, ...]:
    """The rule's diagnostics of `knar check --output-format json` on `copy`."""
    result = run_knar(
        "check", "--output-format", "json", *rule.knar_args, copy.name, cwd=copy.parent
    )
    if result.returncode not in (0, 1):
        raise AssertionError(f"knar check failed (exit {result.returncode}):\n{result.stderr}")
    return tuple(d for d in json.loads(result.stdout) if d["code"] == rule.code)


@functools.lru_cache(maxsize=None)
def fixed_path(rule: RuleFixture, unsafe: bool) -> Path:
    copy = write_copy(rule, "unsafe_fixed" if unsafe else "fixed")
    fix_file(rule, copy, unsafe)
    return copy


def fixed_source(rule: RuleFixture, unsafe: bool = False) -> str:
    """Text of a fixture copy after `knar check --fix` (`--unsafe-fixes` with `unsafe`)."""
    return fixed_path(rule, unsafe).read_text(encoding="utf-8")


@functools.lru_cache(maxsize=None)
def _fixed_functions(rule: RuleFixture, unsafe: bool) -> dict[str, str]:
    text = fixed_source(rule, unsafe)
    return {
        name: ast.get_source_segment(text, node)
        for name, node in function_nodes(text, rule.methods).items()
    }


@functools.lru_cache(maxsize=None)
def _fixable_cases(rule: RuleFixture, unsafe: bool) -> tuple[Case, ...]:
    fixed = _fixed_functions(rule, unsafe)
    text = fixture_text(rule)
    return tuple(
        case
        for case in _expect_cases(rule)
        if ast.get_source_segment(text, functions(rule)[case.name]) != fixed[case.name]
    )


def fixable_cases(rule: RuleFixture, unsafe: bool = False) -> list[Case]:
    """The `expect_cases` whose function source (`ast.get_source_segment`) differs in
    `fixed_source(rule, unsafe)`, in file order."""
    return list(_fixable_cases(rule, unsafe))


@functools.lru_cache(maxsize=None)
def diagnostics(rule: RuleFixture) -> tuple[dict, ...]:
    return diagnostics_of(rule, write_copy(rule, "json"))


def fix_lines(rule: RuleFixture, applicability: str) -> frozenset[int]:
    """`location.row` of every diagnostic whose `fix.applicability` equals `applicability`."""
    return frozenset(
        d["location"]["row"]
        for d in diagnostics(rule)
        if d.get("fix") and d["fix"]["applicability"] == applicability
    )


def diagnostic_lines(rule: RuleFixture) -> frozenset[int]:
    """`location.row` of every diagnostic of the rule."""
    return frozenset(d["location"]["row"] for d in diagnostics(rule))


def import_from(path: Path, name: str) -> types.ModuleType:
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def module_from_source(rule: RuleFixture, source: str, name: str) -> types.ModuleType:
    """Write `source` to the rule's temp dir and import it as module `name`."""
    return import_from(write_copy(rule, "source", source), name)


@functools.lru_cache(maxsize=None)
def original_module(rule: RuleFixture) -> types.ModuleType:
    """The fixture copy, imported as `<module_prefix>_original`."""
    return import_from(write_copy(rule, "original"), f"{rule.module_prefix}_original")


def fixed_module(rule: RuleFixture, unsafe: bool = False) -> types.ModuleType:
    """The fixed copy, imported as `<module_prefix>_fixed` (`_unsafe_fixed` with `unsafe`)."""
    return _fixed_module(rule, unsafe)


@functools.lru_cache(maxsize=None)
def _fixed_module(rule: RuleFixture, unsafe: bool) -> types.ModuleType:
    suffix = "unsafe_fixed" if unsafe else "fixed"
    return import_from(fixed_path(rule, unsafe), f"{rule.module_prefix}_{suffix}")


# ---------------------------------------------------------------------------------------------
# Subjects that override `__eq__`
# ---------------------------------------------------------------------------------------------


@functools.lru_cache(maxsize=None)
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


def base_strategies(extra: Sequence[SearchStrategy] = ()) -> list[SearchStrategy]:
    """The scalar strategies every rule's `values()` starts from: ints, bools, floats (with
    `nan`, `-0.0`, `inf`), text, bytes, `None`, then the rule's `extra` ones, then `eq_int` /
    `eq_str` instances."""
    special_floats = [float("nan"), -0.0, 0.0, float("inf"), float("-inf"), 1.5, -2.5]
    modes = st.sampled_from(EQ_MODES)
    # `.map(int)` / `.map(str)`: without them hypothesis takes an `eq_int` / `eq_str` it finds for
    # a plain integers() / text() draw and fails to replay it (FlakyStrategyDefinition).
    return [
        st.integers().map(int),
        st.booleans(),
        st.floats(),
        st.sampled_from(special_floats),
        st.text(max_size=3).map(str),
        st.binary(max_size=3),
        st.none(),
        *extra,
        st.builds(eq_int, st.integers(), modes, st.booleans()),
        st.builds(eq_str, st.text(max_size=3), modes, st.booleans()),
    ]


def chain_nodes(head: ast.If, lines: Sequence[str]) -> list[ast.If]:
    """The `if` and each `elif` of a chain (an `else` holding an `if` is not one); `lines` are
    the numbered lines of the module the chain is in."""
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


# A shape says how a param is read: ("plain",), ("list",) for the iterable of a `for`, or
# ("namespace", tree) for attribute chains, `tree` mapping each attribute to a subtree, a leaf
# being None.
Shape = tuple


@functools.lru_cache(maxsize=None)
def shapes(rule: RuleFixture, case: Case) -> tuple[Shape, ...]:
    function = functions(rule)[case.name]
    parents = {
        child: parent for parent in ast.walk(function) for child in ast.iter_child_nodes(parent)
    }
    found = []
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
            found.append(("list",))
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
            found.append(("namespace", tree))
        else:
            found.append(("plain",))
    return tuple(found)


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


def arguments_for(rule: RuleFixture, case: Case, leaf: SearchStrategy) -> SearchStrategy[tuple]:
    """One recipe per param of `case`, shaped by how the function uses it, built from `leaf`.

    A param that is the iterable of a `for` -> a list of `leaf`; a param read through attribute
    chains (`obj.kind`, `obj.left.kind`) -> nested `types.SimpleNamespace` carrying `leaf` at each
    chain's leaf; otherwise `leaf`. A param shape it cannot derive raises `ValueError` (never a
    silent skip).
    """
    strategies = []
    for shape in shapes(rule, case):
        if shape[0] == "list":
            strategies.append(st.lists(leaf, max_size=4))
        elif shape[0] == "namespace":
            strategies.append(_namespace_strategy(shape[1], leaf))
        else:
            strategies.append(leaf)
    return st.tuples(*strategies)


def shaped_arguments(rule: RuleFixture, case: Case, *leaves: object) -> tuple:
    """The arguments `arguments_for` would build, with one given leaf recipe per param.

    `leaves[i]` goes where param `i` is read: itself for a plain param, the only element of a
    list for a `for` iterable, the leaf of each attribute chain for a namespace param. The number
    of leaves must equal `len(case.params)`.
    """
    if len(leaves) != len(case.params):
        raise ValueError(f"{case.name} takes {len(case.params)} leaves, got {len(leaves)}")
    case_shapes = shapes(rule, case)
    if len(case_shapes) != len(leaves):
        raise ValueError(f"{case.name} has {len(case_shapes)} shapes, got {len(leaves)} leaves")
    arguments = []
    for shape, leaf in zip(case_shapes, leaves):
        if shape[0] == "list":
            arguments.append([leaf])
        elif shape[0] == "namespace":
            arguments.append(_namespace_value(shape[1], leaf))
        else:
            arguments.append(leaf)
    return tuple(arguments)


def materialise(recipe: object, module: types.ModuleType) -> object:
    """Resolve every `Recipe` (`EnumRef`, ...) against the module, recursively through plain lists
    and namespaces. Every other value is passed on as the same object.

    Decided on `type(recipe)`, never `isinstance`: an input may be a list subclass that must stay
    one, or an object whose `__class__` is overridden and logs each read.
    """
    kind = type(recipe)
    if issubclass(kind, Recipe):
        return recipe.resolve(module)
    if kind is list:
        return [materialise(item, module) for item in recipe]
    if kind is types.SimpleNamespace:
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
    if isinstance(value, (set, frozenset)):
        return "{" + ", ".join(sorted(canonical(item) for item in value)) + "}"
    if isinstance(value, dict):
        items = ", ".join(f"{canonical(key)}: {canonical(item)}" for key, item in value.items())
        return "{" + items + "}"
    if isinstance(value, types.SimpleNamespace):
        items = ", ".join(f"{key}={canonical(item)}" for key, item in vars(value).items())
        return f"namespace({items})"
    return repr(value)


def resolve_callable(module: types.ModuleType, name: str) -> Callable:
    """`module.<name>`; `"Class.method"` is the method of a fresh no-argument instance."""
    class_name, dot, method = name.partition(".")
    if not dot:
        return getattr(module, name)
    return getattr(getattr(module, class_name)(), method)


def run(
    module: types.ModuleType,
    name: str,
    args: Sequence[object],
    *,
    log: list | None = None,
) -> Outcome:
    """Clear `module.CALLS`, materialise `args`, call `module.<name>(*args)`, capture the return
    value or the exception, then `module.CALLS`. See `run_function` for `log`."""
    return run_function(resolve_callable(module, name), module, args, log=log)


def run_function(
    func: Callable,
    module: types.ModuleType,
    args: Sequence[object],
    *,
    log: list | None = None,
) -> Outcome:
    """Like `run`, for a function object whose globals are `module`'s.

    A module without `CALLS` is fine. `log`, a harness side-effect log, is cleared after the
    arguments are made and before the call, and its canonical form is appended to `Outcome.calls`.
    """
    concrete = [materialise(arg, module) for arg in args]
    calls = getattr(module, "CALLS", None)
    if calls is not None:
        calls.clear()
    if log is not None:
        log.clear()
    returned: str | None = None
    raised: tuple[str, str] | None = None
    try:
        returned = canonical(func(*concrete))
    except Exception as error:  # noqa: BLE001 - whatever the function raises is its outcome
        raised = (type(error).__qualname__, canonical(error.args))
    text = "" if calls is None else canonical(calls)
    if log is not None:
        text += f" | {canonical(log)}"
    return Outcome(returned, raised, text)


# ---------------------------------------------------------------------------------------------
# The mechanical conversion, bail-outs ignored
# ---------------------------------------------------------------------------------------------


def find_chain(function: ast.FunctionDef) -> tuple[list[ast.stmt], int]:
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


def alternatives(patterns: list[ast.pattern]) -> ast.pattern:
    if not patterns:
        raise ValueError("an empty collection has no pattern")
    return patterns[0] if len(patterns) == 1 else ast.MatchOr(patterns=patterns)


def rewrite_first_chain(
    rule: RuleFixture,
    name: str,
    subject_of: Callable[[list[ast.expr]], ast.expr],
    pattern_of: Callable[[ast.expr, str], ast.pattern],
    source: str | None = None,
) -> str:
    """Source of function `name` (any function, `# ok` ones included) with its first `if` chain
    rewritten into `match`: `subject_of(tests)` picks the subject from the arms' tests,
    `pattern_of(test, subject_text)` makes each arm's pattern, an `else` becomes `case _:`.
    `source` is a whole module text, default the fixture. Built with `ast` + `ast.unparse`
    (formatting not kept)."""
    text = fixture_text(rule) if source is None else source
    function = function_nodes(text, rule.methods)[name]
    statements, index = find_chain(function)
    arms = chain_nodes(statements[index], source_lines(text))
    subject = subject_of([arm.test for arm in arms])
    subject_text = ast.unparse(subject)
    cases = [
        ast.match_case(pattern=pattern_of(arm.test, subject_text), guard=None, body=arm.body)
        for arm in arms
    ]
    default = arms[-1].orelse
    if default:
        cases.append(ast.match_case(pattern=ast.MatchAs(pattern=None, name=None), body=default))
    statements[index] = ast.Match(subject=subject, cases=cases)
    ast.fix_missing_locations(function)
    return ast.unparse(function)


def compile_function(source: str, name: str, module: types.ModuleType) -> Callable:
    """Compile `source` and exec it in a namespace whose globals are a copy of `module.__dict__`,
    so `CALLS` and the module's other names resolve and `run_function` works. A `SyntaxError`
    propagates."""
    code = compile(source, f"<naive {name}>", "exec")
    namespace = dict(vars(module))
    exec(code, namespace)  # noqa: S102 - the source is made from the repository's own fixture
    return namespace[name]
