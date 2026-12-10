"""Two-arm cases for KNR001 (if-chain-to-match) on a target below Python 3.10: the dict dispatch,
linted with `min-branches = 2`.

The differential harness writes a `knar.toml` holding `[rules.if-chain-to-match]` and
`min-branches = 2` above the copy it lints, and runs knar with `--target-version py39`. The line
directly above the `if` of a chain says what knar does with it then: `# expect: KNR001` means the
chain is reported with an unsafe dict dispatch fix, `# ok: <reason>` means it is not reported.
Every chain marked `expect` has exactly two arms (the `if`, then one `elif` or an `else`), so with
the default `min-branches` of 3 none is reported. Every case is a top-level function whose result
shows which arm ran: the arms of a chain that returns return distinct values, and the arms of a
chain of expression statements append to a list that the function returns.

Ruff's SIM116 needs three comparisons, so it reports no two-arm chain: a chain whose arms all
return literals, which knar leaves to SIM116 from three arms on, is reported here.

This file must stay valid Python 3.8.
"""

import enum


class Color(enum.Enum):
    RED = 1
    GREEN = 2
    BLUE = 3


def tag(name, value=None):
    return (name, value)


# Reported: chains of expression statements.


def expressions_if_and_elif(status):
    calls = []
    # expect: KNR001
    if status == 1:
        calls.append("one")
    elif status == 2:
        calls.append("two")
    return calls


def expressions_if_and_else(status):
    calls = []
    # expect: KNR001
    if status == "a":
        calls.append("first")
    else:
        calls.append(("other", status))
    return calls


def expressions_in_tuples(status):
    calls = []
    # expect: KNR001
    if status in (404, 410):
        calls.append("missing")
    elif status in (500, 502, 503):
        calls.append("retry")
    return calls


def expressions_enum_members(color):
    calls = []
    # expect: KNR001
    if color == Color.RED:
        calls.append("red")
    elif color == Color.GREEN:
        calls.append("green")
    return calls


# Reported: chains of `return` with an else.


def returns_if_and_else(status):
    # expect: KNR001
    if status == 1:
        return tag("one")
    else:
        return tag("other", status)


def returns_in_tuple_and_else(status):
    # expect: KNR001
    if status in (500, 502, 503):
        return tag("retry")
    else:
        return tag("other", status)


def returns_literals_if_and_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    else:
        return "other"


# Not reported.


def single_if(status):
    calls = []
    # ok: one arm
    if status == 1:
        calls.append("one")
    return calls


def two_returns_without_else(status):
    # ok: without an else, the chain falls through to the code after it
    if status == 1:
        return tag("one")
    elif status == 2:
        return tag("two")
    return tag("neither")


def two_arms_with_an_is_none_arm(status):
    calls = []
    # ok: an `is None` arm
    if status is None:
        calls.append("none")
    elif status == 1:
        calls.append("one")
    return calls
