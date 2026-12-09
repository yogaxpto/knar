"""Where KNR001's dict dispatch differs from the `if`/`elif` chain: why the fix is Unsafe.

Each test fixes a small chain with `--fix --unsafe-fixes --target-version py39` and runs it before
and after. The enum alias test is the opposite: a place where the dispatch must not differ.
"""

import itertools

import differential_harness as shared
import pytest
from knr001_dispatch_harness import (
    Outcome,
    knar_fix,
    module_from_source,
    run,
)

COUNTER = itertools.count()

PRELUDE = """
import enum

CALLS = []


def label(text):
    CALLS.append(text)
    return text


class Color(enum.Enum):
    RED = 1
    CRIMSON = 1  # an alias: Color.CRIMSON is Color.RED
    BLUE = 2

"""

NUMBERS = """
def pick(status):
    if status == 1:
        return label("one")
    elif status == 2:
        return label("two")
    elif status == 3:
        return label("three")
    else:
        return label("other")
"""

COLORS = """
def pick(color):
    if color == Color.RED:
        return label("red")
    elif color == Color.CRIMSON:
        return label("crimson")
    elif color == Color.BLUE:
        return label("blue")
    else:
        return label("other")
"""


def before_and_after(body, args):
    """Run `pick` of the chain `body` before and after the fix; the fixed source comes last."""
    source = PRELUDE + body
    fixed = knar_fix(source, unsafe=True)
    assert ".get(" in fixed, f"knar did not rewrite the chain into a dict dispatch:\n{fixed}"
    n = next(COUNTER)
    original = module_from_source(source, f"knr001_dispatch_differs_original_{n}")
    after = module_from_source(fixed, f"knr001_dispatch_differs_fixed_{n}")
    return run(original, "pick", args), run(after, "pick", args), fixed


def test_an_unhashable_subject_raises_in_the_dispatch_and_not_in_the_chain():
    before, after, _ = before_and_after(NUMBERS, ([1],))

    assert before == Outcome("'other'", None, "['other']")
    assert after.returned is None
    assert after.raised is not None
    assert after.raised[0] == "TypeError"
    assert "unhashable" in after.raised[1]


def test_an_int_subclass_overriding_only_eq_is_unhashable_in_the_dispatch():
    subject = shared.eq_int(1, "always", hashable=False)

    before, after, _ = before_and_after(NUMBERS, (subject,))

    assert before.returned == "'one'"
    assert before.raised is None
    assert after.returned is None
    assert after.raised is not None
    assert after.raised[0] == "TypeError"


def test_a_subject_whose_eq_and_hash_disagree_gets_another_answer():
    # Equal to everything, but hashing as 5, which is no key: the chain stops at the first arm, the
    # lookup finds nothing and falls to the default.
    subject = shared.eq_int(5, "always", hashable=True)

    before, after, _ = before_and_after(NUMBERS, (subject,))

    assert before.returned == "'one'"
    assert after.returned == "'other'"
    assert before != after


def test_a_str_subclass_with_a_disagreeing_hash_gets_another_answer():
    words = NUMBERS.replace("== 1", "== 'a'").replace("== 2", "== 'b'").replace("== 3", "== 'c'")
    subject = shared.eq_str("zzz", "always", hashable=True)

    before, after, _ = before_and_after(words, (subject,))

    assert before.returned == "'one'"
    assert after.returned == "'other'"


class ColorRef(shared.Recipe):
    def __init__(self, member):
        self.member = member

    def resolve(self, module):
        return module.Color[self.member]


@pytest.mark.parametrize("member", ["RED", "CRIMSON", "BLUE"])
def test_enum_aliases_keep_the_first_arm_winning(member):
    # `Color.RED` and `Color.CRIMSON` are the same member, so the chain always takes the first arm.
    # The dispatch lists its keys reversed: the first arm's entry is written last and wins.
    before, after, fixed = before_and_after(COLORS, (ColorRef(member),))

    assert after == before
    assert before.returned == ("'blue'" if member == "BLUE" else "'red'")
    dispatch = fixed[fixed.index("def pick") :]
    keys = [dispatch.index(f"Color.{name}") for name in ("BLUE", "CRIMSON", "RED")]
    assert keys == sorted(keys), f"the keys are not reversed:\n{dispatch}"
