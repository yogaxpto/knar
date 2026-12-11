"""Differential harness for KNR002: runs each fixture function and method before and after the fix.

A binding of `differential_harness` to the KNR002 fixture, plus what only KNR002 needs: the input
values of `isinstance` (builtin subclasses, ABC instances, objects that claim another `__class__`,
the fixture's own classes), the side-effect log and the mechanical `isinstance` -> `match` rewrite.

All loaders are cached for the session (`functools.cache`). knar runs on copies in a
`tempfile.mkdtemp` directory, never on the fixture itself.
"""

from __future__ import annotations

import abc
import ast
import collections.abc
import decimal
import fractions
import functools
import numbers
import types
from collections.abc import Callable, Iterator, Sequence
from dataclasses import dataclass
from pathlib import Path

import differential_harness as shared
from differential_harness import REPO_ROOT, Case, Outcome
from hypothesis import strategies as st
from hypothesis.strategies import SearchStrategy

__all__ = [
    "FIXTURE",
    "Case",
    "Outcome",
    "arguments_for",
    "case_for",
    "chain_constants",
    "chain_instances",
    "compared_constants",
    "diagnostic_lines",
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
    "shaped_arguments",
    "values",
]

RULE = shared.RuleFixture(
    "KNR002",
    REPO_ROOT / "resources/test/fixtures/KNR002.py",
    "knr002",
    methods=True,
    knar_args=("--target-version", "py310"),
)
FIXTURE: Path = RULE.fixture

# The harness side-effect log: what the inputs below do when `isinstance` or `match` asks them
# something. `run` clears it before each call and puts its canonical form into `Outcome.calls`, so
# two runs that ask an input in a different order, or a different number of times, differ.
LOG: list[tuple[str, str]] = []


# ---------------------------------------------------------------------------------------------
# The fixture, parsed and run
# ---------------------------------------------------------------------------------------------


def expect_cases() -> list[Case]:
    """Every function and method of a top-level class holding a `# expect: KNR002`, in file order."""
    return shared.expect_cases(RULE)


def case_for(name: str) -> Case:
    """The `Case` of any function or method (`"Class.method"`), `# ok` ones included."""
    return shared.case_for(RULE, name)


def fixed_source(unsafe: bool = False) -> str:
    """Text of a fixture copy after `knar check --fix [--unsafe-fixes] --target-version py310`."""
    return shared.fixed_source(RULE, unsafe)


def fixable_cases(unsafe: bool = False) -> list[Case]:
    """The `expect_cases()` whose source differs in `fixed_source(unsafe)`."""
    return shared.fixable_cases(RULE, unsafe)


def diagnostic_lines() -> frozenset[int]:
    """`location.row` of every KNR002 diagnostic of `knar check --output-format json`."""
    return shared.diagnostic_lines(RULE)


def fix_lines(applicability: str) -> frozenset[int]:
    """Rows whose `fix.applicability` is `"safe"`, `"unsafe"` or `"display-only"`."""
    return shared.fix_lines(RULE, applicability)


def original_module() -> types.ModuleType:
    """The fixture copy, imported as `knr002_original`."""
    return shared.original_module(RULE)


def fixed_module(unsafe: bool = False) -> types.ModuleType:
    """The fixed copy, imported as `knr002_fixed` (`knr002_unsafe_fixed` with `unsafe`)."""
    return shared.fixed_module(RULE, unsafe)


def run(module: types.ModuleType, name: str, args: Sequence[object]) -> Outcome:
    """Call `module.<name>` (`"Class.method"` on a fresh instance) and capture its `Outcome`."""
    return shared.run(module, name, args, log=LOG)


def run_function(func: Callable, module: types.ModuleType, args: Sequence[object]) -> Outcome:
    """Like `run`, for a function object whose globals are `module`'s."""
    return shared.run_function(func, module, args, log=LOG)


def materialise(recipe: object, module: types.ModuleType) -> object:
    """Resolve every recipe (`ClassInstance`, ...) against `module`."""
    return shared.materialise(recipe, module)


def module_from_source(source: str, name: str) -> types.ModuleType:
    """Import the module text `source`, written to the harness temp dir, as module `name`."""
    return shared.module_from_source(RULE, source, name)


def knar_fix(source: str, unsafe: bool = False) -> str:
    """`source` after `knar check --fix [--unsafe-fixes] --target-version py310` on a temp copy."""
    copy = shared.write_copy(RULE, "inline", source)
    shared.fix_file(RULE, copy, unsafe)
    return copy.read_text(encoding="utf-8")


def knar_diagnostics(source: str) -> list[dict]:
    """The KNR002 json diagnostics of `knar check` (`--target-version py310`) on a temp copy."""
    return list(shared.diagnostics_of(RULE, shared.write_copy(RULE, "inline", source)))


# ---------------------------------------------------------------------------------------------
# Values that `isinstance` and `match` are asked about
# ---------------------------------------------------------------------------------------------


class IntSub(int):
    pass


class FloatSub(float):
    pass


class StrSub(str):
    pass


class BytesSub(bytes):
    pass


class ListSub(list):
    pass


class TupleSub(tuple):
    pass


class DictSub(dict):
    pass


class SetSub(set):
    pass


class FrozensetSub(frozenset):
    pass


BUILTIN_SUBCLASSES: dict[type, type] = {
    int: IntSub,
    float: FloatSub,
    str: StrSub,
    bytes: BytesSub,
    list: ListSub,
    tuple: TupleSub,
    dict: DictSub,
    set: SetSub,
    frozenset: FrozensetSub,
}


class MyMapping(collections.abc.Mapping):
    """A concrete `Mapping` that is not a `dict`."""

    def __getitem__(self, key):
        raise KeyError(key)

    def __iter__(self):
        return iter(())

    def __len__(self):
        return 0


class MySequence(collections.abc.Sequence):
    """A concrete `Sequence` that is not a `list` or a `tuple`."""

    def __getitem__(self, index):
        return (1, 2)[index]

    def __len__(self):
        return 2


class VirtualNumber:
    """A class that is a `numbers.Number` only because it is registered with it."""


numbers.Number.register(VirtualNumber)


class Quacker(abc.ABC):
    """An ABC that accepts every class with a `quack` method through `__subclasshook__`."""

    @abc.abstractmethod
    def quack(self):
        raise NotImplementedError

    @classmethod
    def __subclasshook__(cls, subclass):
        if cls is Quacker:
            return hasattr(subclass, "quack") or NotImplemented
        return NotImplemented


class Duck:
    """Accepted by `Quacker` without inheriting from it."""

    def quack(self):
        return "quack"


class Disguised:
    """An object whose `__class__` is another class; every read of it is logged."""

    def __init__(self, claimed: type) -> None:
        self._claimed = claimed

    @property
    def __class__(self):
        LOG.append(("__class__", self._claimed.__qualname__))
        return self._claimed

    def __repr__(self) -> str:
        return f"Disguised({self._claimed.__qualname__})"


# What a `Disguised` can claim to be, and what a fixture class it can claim is called.
CLAIMS: dict[str, type] = {
    **{cls.__name__: cls for cls in (int, bool, float, str, bytes, list, tuple, dict, set, type)},
    "object": object,
    "numbers.Number": numbers.Number,
    "collections.abc.Mapping": collections.abc.Mapping,
    "collections.abc.Sequence": collections.abc.Sequence,
}

FIXTURE_CLASSES = (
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
)


@dataclass(frozen=True)
class ClassInstance(shared.Recipe):
    """Recipe for `module.<name>()`, an instance of a class of the fixture."""

    name: str

    def resolve(self, module: types.ModuleType) -> object:
        return getattr(module, self.name)()


@dataclass(frozen=True)
class ClassRef(shared.Recipe):
    """Recipe for the class object `module.<name>`."""

    name: str

    def resolve(self, module: types.ModuleType) -> object:
        return getattr(module, self.name)


@dataclass(frozen=True)
class DisguisedAs(shared.Recipe):
    """Recipe for a `Disguised` claiming a builtin or ABC (a key of `CLAIMS`), or else the class
    `module.<claim>` of the fixture."""

    claim: str

    def resolve(self, module: types.ModuleType) -> object:
        claimed = CLAIMS[self.claim] if self.claim in CLAIMS else getattr(module, self.claim)
        return Disguised(claimed)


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
        st.sampled_from([ClassRef(name) for name in FIXTURE_CLASSES]),
    ]


def _builtin_subclass_instances() -> list[SearchStrategy]:
    ints = st.integers(-2, 2)
    return [
        ints.map(IntSub),
        st.floats().map(FloatSub),
        st.text(max_size=3).map(StrSub),
        st.binary(max_size=3).map(BytesSub),
        st.lists(ints, max_size=2).map(ListSub),
        st.lists(ints, max_size=2).map(TupleSub),
        st.dictionaries(st.integers(0, 2), ints, max_size=2).map(DictSub),
        st.sets(ints, max_size=2).map(SetSub),
        st.frozensets(ints, max_size=2).map(FrozensetSub),
    ]


def _abc_instances() -> list[SearchStrategy]:
    return [
        st.builds(MyMapping),
        st.builds(MySequence),
        st.builds(VirtualNumber),
        st.builds(fractions.Fraction, st.integers(-3, 3), st.integers(1, 3)),
        st.sampled_from(["0", "1.5", "-2", "NaN", "Infinity"]).map(decimal.Decimal),
        st.builds(Duck),
    ]


def _disguised() -> list[SearchStrategy]:
    claims = [*CLAIMS, *FIXTURE_CLASSES]
    return [st.sampled_from([DisguisedAs(claim) for claim in claims])]


def _fixture_instances() -> list[SearchStrategy]:
    return [st.sampled_from([ClassInstance(name) for name in FIXTURE_CLASSES])]


def _base_values() -> SearchStrategy:
    return st.one_of(
        *shared.base_strategies(
            [
                *_plain_containers(),
                *_builtin_subclass_instances(),
                *_abc_instances(),
                *_disguised(),
                *_fixture_instances(),
            ]
        )
    )


def values(case: Case | None = None) -> SearchStrategy:
    """One input recipe: scalars, builtin subclasses, containers, ABC instances, `__class__`
    overrides, fixture class instances; with `case`, also `chain_instances(case)` and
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


# ---------------------------------------------------------------------------------------------
# An instance of every class a chain checks
# ---------------------------------------------------------------------------------------------


def _samples() -> dict[object, list[object]]:
    """Instances by class, for the classes whose `cls()` is not enough or not allowed."""
    samples: dict[object, list[object]] = {
        bool: [True],
        int: [3],
        float: [1.5],
        complex: [1j],
        str: ["a"],
        bytes: [b"a"],
        bytearray: [bytearray(b"a")],
        list: [[1]],
        tuple: [(1,)],
        dict: [{"k": 1}],
        set: [{1}],
        frozenset: [frozenset({1})],
        object: [object()],
        type: [int],
        numbers.Number: [fractions.Fraction(1, 2), VirtualNumber()],
        collections.abc.Mapping: [MyMapping()],
        collections.abc.Sequence: [MySequence()],
    }
    for base, subclass in BUILTIN_SUBCLASSES.items():
        samples[base].append(subclass(samples[base][0]))
    return samples


def _flatten(classinfo: object) -> Iterator[object]:
    if isinstance(classinfo, tuple):
        for item in classinfo:
            yield from _flatten(item)
    elif isinstance(classinfo, types.UnionType):
        yield from classinfo.__args__
    else:
        yield classinfo


@functools.cache
def _checked_classes(case: Case) -> tuple[type, ...]:
    """Every class the `isinstance` calls of the case's function name, resolved in the original
    module (a tuple constant or a union alias by member); a name the module does not define, such
    as a class local to the function, is left out."""
    module_names = vars(original_module())
    found: dict[type, None] = {}
    for node in ast.walk(shared.functions(RULE)[case.name]):
        if not (
            isinstance(node, ast.Call)
            and isinstance(node.func, ast.Name)
            and node.func.id == "isinstance"
            and len(node.args) == 2
            and not node.keywords
            and not any(isinstance(arg, ast.Starred) for arg in node.args)
        ):
            continue
        try:
            classinfo = eval(ast.unparse(node.args[1]), module_names)
        except NameError:
            continue
        found.update((cls, None) for cls in _flatten(classinfo) if isinstance(cls, type))
    return tuple(found)


def _instances_of(cls: type) -> list[object]:
    module = original_module()
    if cls.__module__ == module.__name__ and getattr(module, cls.__name__, None) is cls:
        return [ClassInstance(cls.__name__)]
    samples = _samples()
    if cls in samples:
        return samples[cls]
    try:
        return [cls()]
    except TypeError as error:
        raise ValueError(f"no instance of {cls!r} for the differential harness: {error}") from error


def chain_instances(case: Case) -> list[object]:
    """Recipes of at least one instance of every class the case's chains check."""
    found: dict[tuple[type, str], object] = {}
    for cls in _checked_classes(case):
        for instance in _instances_of(cls):
            found.setdefault((type(instance), repr(instance)), instance)
    return list(found.values())


class EqualTo:
    """An object that is not a `str` or an `int` and equals one constant: it gets past the
    `isinstance` arms of a chain and reaches the `==` and `in` arm that compares the constant."""

    def __init__(self, constant: object) -> None:
        self.constant = constant

    def __eq__(self, other: object) -> bool:
        return bool(other == self.constant)

    def __hash__(self) -> int:
        return hash(self.constant)

    def __repr__(self) -> str:
        return f"EqualTo({self.constant!r})"


def compared_constants(rule: shared.RuleFixture, case: Case) -> list[object]:
    """Inputs that reach a non-`isinstance` arm of the case's function: every constant the
    function compares with `==`, `is`, `in` (a collection's elements too), and, for each one but
    `None`, an `EqualTo` of it. In source order, deduplicated."""
    found: dict[tuple[str, str], object] = {}
    for node in ast.walk(shared.functions(rule)[case.name]):
        if not isinstance(node, ast.Compare):
            continue
        for operand in (node.left, *node.comparators):
            collection = isinstance(operand, ast.Tuple | ast.List | ast.Set)
            for element in operand.elts if collection else [operand]:
                if not isinstance(element, ast.Constant):
                    continue
                recipes = [element.value]
                if element.value is not None:
                    recipes.append(EqualTo(element.value))
                for recipe in recipes:
                    found.setdefault((type(recipe).__name__, repr(recipe)), recipe)
    return list(found.values())


@functools.cache
def chain_constants(case: Case) -> list[object]:
    """`compared_constants` of the case in the KNR002 fixture."""
    return compared_constants(RULE, case)


def arguments_for(case: Case) -> SearchStrategy[tuple]:
    """One recipe per param of `case`, shaped by how the function uses it."""
    return shared.arguments_for(RULE, case, values(case))


def shaped_arguments(case: Case, *leaves: object) -> tuple:
    """The arguments `arguments_for(case)` would build, with one given leaf recipe per param."""
    return shared.shaped_arguments(RULE, case, *leaves)


# ---------------------------------------------------------------------------------------------
# The mechanical conversion, bail-outs ignored
# ---------------------------------------------------------------------------------------------


def _isinstance_calls(test: ast.expr) -> list[ast.Call]:
    """The `isinstance(subject, classinfo)` calls of an arm's test: the test itself, or the
    operands of its `or`."""
    operands = (
        test.values if isinstance(test, ast.BoolOp) and isinstance(test.op, ast.Or) else [test]
    )
    calls = []
    for operand in operands:
        if not (
            isinstance(operand, ast.Call)
            and isinstance(operand.func, ast.Name)
            and operand.func.id == "isinstance"
            and len(operand.args) == 2
        ):
            raise ValueError(f"no mechanical pattern for `{ast.unparse(test)}`")
        calls.append(operand)
    return calls


def _subject_of(tests: list[ast.expr]) -> ast.expr:
    return _isinstance_calls(tests[0])[0].args[0]


def _class_pattern(node: ast.expr) -> ast.pattern:
    if not isinstance(node, ast.Name | ast.Attribute):
        raise TypeError(f"no class pattern for `{ast.unparse(node)}`")
    return ast.MatchClass(cls=node, patterns=[], kwd_attrs=[], kwd_patterns=[])


def _test_pattern(test: ast.expr, subject: str) -> ast.pattern:
    patterns: list[ast.pattern] = []
    for call in _isinstance_calls(test):
        if ast.unparse(call.args[0]) != subject:
            raise ValueError(f"`{ast.unparse(call)}` does not test `{subject}`")
        classinfo = call.args[1]
        if isinstance(classinfo, ast.Tuple):
            patterns.extend(_class_pattern(element) for element in classinfo.elts)
        else:
            patterns.append(_class_pattern(classinfo))
    return shared.alternatives(patterns)


def naive_match_source(name: str, source: str | None = None) -> str:
    """The function's first `if` chain rewritten mechanically into `match`, bail-outs ignored.

    `isinstance(s, C)` -> `case C():`, a tuple -> `case C1() | C2():`, `or` -> `|`, `else` ->
    `case _:`. `source` is a whole module text, default the fixture. Built with `ast` +
    `ast.unparse` (formatting not kept).
    """
    return shared.rewrite_first_chain(RULE, name, _subject_of, _test_pattern, source)


def naive_function(name: str, source: str | None = None) -> Callable:
    """Compile `naive_match_source(name, source)` into a function runnable by `run_function`.

    Without `source` its globals are a copy of the fixture's. With one, the module text is run in
    a fresh namespace and the function is then redefined there, so the module's own names
    (`isinstance`, aliases) are the ones the `match` sees. A method is bound to a fresh instance.
    """
    function_source = naive_match_source(name, source)
    class_name, dot, method = name.partition(".")
    method = method if dot else name
    if source is None:
        function = shared.compile_function(function_source, method, original_module())
        namespace = None
    else:
        namespace = {"__name__": "knr002_naive"}
        exec(compile(source, "<naive module>", "exec"), namespace)  # noqa: S102 - test input
        exec(compile(function_source, f"<naive {name}>", "exec"), namespace)  # noqa: S102
        function = namespace[method]
    if not dot:
        return function
    owner = getattr(original_module(), class_name) if namespace is None else namespace[class_name]
    return types.MethodType(function, owner())
