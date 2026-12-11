"""What the partial-chain tests of KNR001 and KNR002 share.

A partial chain is an `if` / `elif` chain whose first k arms fit a `match` and whose arm k + 1 does
not: the fix writes the first k arms as `case` arms and the rest of the chain, from arm k + 1 on and
with `elif` turned into `if`, under `case _:`. A fixture lists them as top-level functions named
`partial_*`, each in a section under a comment line at column 0 that starts with `# Reported,` and
names the fix the section's chains get (`safe fix`, `unsafe fix`, `display-only fix`,
`display-only fix or no fix`, `no fix`) and holds the words `partial chains`.
"""

from __future__ import annotations

import ast

import differential_harness as shared
from differential_harness import Case, RuleFixture

SECTION_LABELS = {
    "safe fix": "safe",
    "unsafe fix": "unsafe",
    "display-only fix": "display-only",
    "display-only fix or no fix": "display-only-or-none",
    "no fix": "none",
}


def partial_names(rule: RuleFixture) -> list[str]:
    """The functions of the rule's fixture named `partial_*`, in file order."""
    return [
        name for name in shared.functions(rule) if name.rpartition(".")[2].startswith("partial_")
    ]


def section_of(rule: RuleFixture, name: str) -> str:
    """What the fixture says about the fix of function `name`: `"safe"`, `"unsafe"`,
    `"display-only"`, `"display-only-or-none"` or `"none"`, read from the closest `# Reported,`
    comment line above it. Raises `ValueError` when that section is not one of partial chains."""
    lines = shared.fixture_lines(rule)
    for index in range(shared.functions(rule)[name].lineno - 2, -1, -1):
        line = lines[index]
        if line.startswith(("# Reported", "# Not reported")):
            label = line.removeprefix("# Reported, ").partition(":")[0]
            if not line.startswith("# Reported, ") or "partial chains" not in line:
                raise ValueError(f"{name} is not under a partial chains section: {line!r}")
            return SECTION_LABELS[label]
    raise ValueError(f"{name} is not under a section comment")


def cases_in(rule: RuleFixture, *sections: str) -> list[Case]:
    """The `Case` of every `partial_*` function whose section is one of `sections` (all of them
    when none is given), in file order."""
    return [
        shared.case_for(rule, name)
        for name in partial_names(rule)
        if not sections or section_of(rule, name) in sections
    ]


def rows(case: Case) -> frozenset[int]:
    """The lines of the chains of a case: where knar puts its diagnostics."""
    return frozenset(case.chain_lines)


def function_node(rule: RuleFixture, text: str, name: str) -> ast.FunctionDef:
    return shared.function_nodes(text, rule.methods)[name]


def partial_shape(rule: RuleFixture, text: str, name: str) -> tuple[ast.Match, ast.If]:
    """The one `match` of function `name` in the module `text` and the `if` that its last arm,
    `case _:`, holds alone. Raises `AssertionError` when the function does not have that shape."""
    function = function_node(rule, text, name)
    matches = [node for node in ast.walk(function) if isinstance(node, ast.Match)]
    assert len(matches) == 1, f"{name}: {len(matches)} `match` statements\n{ast.unparse(function)}"
    match = matches[0]
    last = match.cases[-1]
    wildcard = (
        isinstance(last.pattern, ast.MatchAs)
        and last.pattern.pattern is None
        and last.pattern.name is None
        and last.guard is None
    )
    assert wildcard, f"{name}: the last arm is not `case _:`\n{ast.unparse(function)}"
    assert len(last.body) == 1 and isinstance(last.body[0], ast.If), (
        f"{name}: `case _:` does not hold one `if`\n{ast.unparse(function)}"
    )
    return match, last.body[0]


def assert_partial_chain(rule: RuleFixture, case: Case, fixed: str, *, min_branches: int) -> int:
    """Assert that the fixed module text `fixed` holds the case's chain as a partial `match`.

    The chain became one `case` per arm of its prefix and a last `case _:` holding the rest of the
    chain verbatim as an `if` on a line that starts with `if`. The prefix has at least one arm and
    `min_branches - 1` at least. The bodies of the prefix arms and the rest are the original ones
    (compared as syntax trees, so a re-indented body passes). Returns the number of prefix arms.
    """
    name = case.name
    match, rest = partial_shape(rule, fixed, name)
    prefix = len(match.cases) - 1

    assert prefix >= 1, f"{name}: no `case` besides `case _:`"
    assert prefix + 1 >= min_branches, f"{name}: {prefix} arms in the prefix, {min_branches=}"
    line = shared.source_lines(fixed)[rest.lineno - 1].lstrip()
    assert line.startswith("if"), f"{name}: the rest starts with {line!r}, not an `if`"

    original = shared.functions(rule)[name]
    head = next(
        node
        for node in ast.walk(original)
        if isinstance(node, ast.If) and node.lineno == case.chain_lines[0]
    )
    arms = shared.chain_nodes(head, shared.fixture_lines(rule))
    assert prefix < len(arms), f"{name}: the chain has {len(arms)} `if` / `elif` arms"
    for arm, converted in zip(arms, match.cases[:-1], strict=False):
        assert [ast.dump(s) for s in converted.body] == [ast.dump(s) for s in arm.body], (
            f"{name}: the body of the arm at line {arm.lineno} changed"
        )
    assert ast.dump(rest) == ast.dump(arms[prefix]), (
        f"{name}: the rest is not the chain from line {arms[prefix].lineno} on, verbatim"
    )
    return prefix
