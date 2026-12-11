"""Two-arm cases for KNR001 (if-chain-to-match), linted with `min-branches = 2`.

The differential harness writes a `knar.toml` holding `[rules.if-chain-to-match]` and
`min-branches = 2` above the copy it lints. The line directly above the `if` of a chain says what
knar does with it then: `# expect: KNR001` means the chain is reported with a safe `match` fix,
`# ok: <reason>` means it is not reported. Every chain marked `expect` has exactly two arms (the
`if`, then one `elif` or an `else`), so with the default `min-branches` of 3 none is reported.
Every case is a top-level function; its arms return distinct values or make distinct calls.
"""

import enum

CALLS = []
LIMIT = 10


class Color(enum.Enum):
    RED = 1
    GREEN = 2
    BLUE = 3


def handle(name):
    CALLS.append(name)


# Reported: an `if` and an `elif`.


def if_and_elif_returns(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"


def if_and_elif_side_effects(status):
    # expect: KNR001
    if status == 200:
        handle("ok")
    elif status == 404:
        handle("missing")
    return "done"


def if_and_elif_in_tuples(status):
    # expect: KNR001
    if status in (500, 502, 503):
        return "retry"
    elif status in (404, 410):
        return "missing"


def if_and_elif_or_of_comparisons(status):
    # expect: KNR001
    if status == 1 or status == 2:
        return "low"
    elif status == 3:
        return "high"


def if_and_elif_enum_members(color):
    # expect: KNR001
    if color == Color.RED:
        return "red"
    elif color == Color.GREEN:
        return "green"


def if_and_elif_singletons(flag):
    # expect: KNR001
    if flag is None:
        return "none"
    elif flag is True:
        return "true"


def if_and_elif_raise_then_fall_through(status):
    # expect: KNR001
    if status == 1:
        raise ValueError("one")
    elif status == 2:
        return "two"
    return "neither"


# Reported: an `if` and an `else`.


def if_and_else_returns(status):
    # expect: KNR001
    if status == 1:
        return "one"
    else:
        return "other"


def if_and_else_side_effects(status):
    # expect: KNR001
    if status == "a":
        CALLS.append("first")
    else:
        CALLS.append(("other", status))


def if_and_else_in_tuple(status):
    # expect: KNR001
    if status in ("a", "b"):
        return "early"
    else:
        return "late"


def if_and_else_attribute_subject(event):
    # expect: KNR001
    if event.kind == "click":
        return "clicked"
    else:
        return "other"


def if_and_else_in_a_loop(items):
    results = []
    for item in items:
        # expect: KNR001
        if item == 1:
            results.append("one")
        else:
            results.append("other")
    return results


def two_chains_in_one_function(left, right):
    # expect: KNR001
    if left == 1:
        CALLS.append("left one")
    elif left == 2:
        CALLS.append("left two")
    # expect: KNR001
    if right == "x":
        return "right x"
    else:
        return "right other"


# Reported, safe fix: partial chains of two arms. The first arm fits and the second does not:
# one `case` besides `case _:`, which holds the second arm as an `if`.


def partial_two_arms_whose_subject_changes(left, right):
    # expect: KNR001
    if left == 1:
        return "left"
    elif right == 2:
        return "right"


# Not reported.


def single_if(status):
    # ok: one arm
    if status == 1:
        return "one"


def two_arms_with_a_capture_pattern(status):
    # ok: `case LIMIT:` would be a capture pattern
    if status == LIMIT:
        return "limit"
    elif status == 2:
        return "two"


def two_arms_with_not_equal(status):
    # ok: `!=` is not supported
    if status != 1:
        return "not one"
    else:
        return "one"


def two_arms_mixing_isinstance_and_comparison(status):
    # ok: mixes isinstance and comparison arms
    if isinstance(status, int):
        return "int"
    elif status == "a":
        return "a"
