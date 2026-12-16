"""Cases for KNR001 (if-chain-to-match).

The line directly above the `if` of a chain says what knar does with it:
`# expect: KNR001` means the chain is reported, `# ok: <reason>` means it is not.
Every case is a top-level function; its arms return distinct values.
"""

import enum
import os.path as osp
import sys
import types
from os import path

CALLS = []
ITEMS = [1, 2, 3]
LIMIT = 10
OTHER = 20


class Color(enum.Enum):
    RED = 1
    GREEN = 2
    BLUE = 3


mod = types.SimpleNamespace(Color=Color)


def get():
    return 1


def handle_ok():
    CALLS.append("ok")


def handle_missing():
    CALLS.append("missing")


def retry():
    CALLS.append("retry")


def fail(status):
    CALLS.append(("fail", status))


# Reported: the example of the guide, verbatim.


def guide_example(status):
    # expect: KNR001
    if status == 200:
        handle_ok()
    elif status == 404 or status == 410:
        handle_missing()
    elif status in (500, 502, 503):
        retry()
    else:
        fail(status)


# Reported: one case per trigger shape.


def int_literals(status):
    # expect: KNR001
    if status == 200:
        return "ok"
    elif status == 404:
        return "missing"
    elif status == 500:
        return "error"


def negative_numbers(status):
    # expect: KNR001
    if status == -1:
        return "minus one"
    elif status == -2:
        return "minus two"
    elif status == -3:
        return "minus three"


def float_literals(status):
    # expect: KNR001
    if status == 1.5:
        return "one and a half"
    elif status == -2.5:
        return "minus two and a half"
    elif status == 0.25:
        return "a quarter"


def complex_literals(status):
    # expect: KNR001
    if status == 1j:
        return "i"
    elif status == 2.5j:
        return "two and a half i"
    elif status == 3j:
        return "three i"


def str_literals(status):
    # expect: KNR001
    if status == "a":
        return "first"
    elif status == "b":
        return "second"
    elif status == "c":
        return "third"


def implicit_concatenated_str(status):
    # expect: KNR001
    if status == "a" "b":
        return "first"
    elif status == "c" 'd':
        return "second"
    elif status == "e":
        return "third"


def bytes_literals(status):
    # expect: KNR001
    if status == b"a":
        return "first"
    elif status == b"b":
        return "second"
    elif status == b"c":
        return "third"


def dotted_names(status):
    # expect: KNR001
    if status == Color.RED:
        return "red"
    elif status == Color.GREEN:
        return "green"
    elif status == mod.Color.BLUE:
        return "blue"


def is_singletons(status):
    # expect: KNR001
    if status is None:
        return "none"
    elif status is True:
        return "true"
    elif status is False:
        return "false"


def in_tuple(status):
    # expect: KNR001
    if status in (1, 2):
        return "low"
    elif status in (3, 4):
        return "middle"
    elif status in (5, 6):
        return "high"


def in_list(status):
    # expect: KNR001
    if status in [1, 2]:
        return "low"
    elif status in ["a", "b"]:
        return "letters"
    elif status in [-3, -4]:
        return "negative"


def in_set(status):
    # expect: KNR001
    if status in {1, 2}:
        return "low"
    elif status in {b"a", b"b"}:
        return "bytes"
    elif status in {7}:
        return "seven"


def or_of_comparisons(status):
    # expect: KNR001
    if status == 1 or status == 2:
        return "low"
    elif status == 3 or status == 4 or status == 5:
        return "middle"
    elif status == 6 or status in (7, 8) or status is None:
        return "high"


def flipped_comparisons(status):
    # expect: KNR001
    if 1 == status:
        return "one"
    elif Color.RED == status:
        return "red"
    elif -2.5 == status:
        return "minus two and a half"


def three_arms_with_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    else:
        return "other"


def three_arms_without_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def many_arms(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    elif status == 4:
        return "four"
    elif status == 5:
        return "five"
    elif status == 6:
        return "six"
    elif status == 7:
        return "seven"
    else:
        return "other"


def comment_after_the_colon(status):
    # expect: KNR001
    if status == 1:  # one
        # a comment in a body
        return "one"
    elif status == 2:  # two
        return "two"
    else:  # anything else
        return "other"


def nested_chains(status):
    # expect: KNR001
    if status == 1:
        kind = "x" if status else "y"
        # expect: KNR001
        if kind == "a":
            return "one a"
        elif kind == "b":
            return "one b"
        elif kind == "c":
            return "one c"
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def chain_in_the_else_branch(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    else:
        # expect: KNR001
        if status == 3:
            return "three"
        elif status == 4:
            return "four"
        elif status == 5:
            return "five"


def nested_short_chain(status):
    # expect: KNR001
    if status == 1:
        # ok: two arms
        if status == 2:
            return "one two"
        elif status == 3:
            return "one three"
    elif status == 4:
        return "four"
    elif status == 5:
        return "five"


def cross_type_values_are_not_duplicates(status):
    # expect: KNR001
    if status == 1:
        return "int"
    elif status == 1.0:
        return "float"
    elif status == "1":
        return "str"


def different_float_spellings_are_not_duplicates(status):
    # expect: KNR001
    if status == 1.0:
        return "one point zero"
    elif status == 1.00:
        return "one point zero zero"
    elif status == 2.0:
        return "two point zero"


# Reported, no fix.


def equals_singletons(status):
    # expect: KNR001
    if status == None:
        return "none"
    elif status == True:
        return "true"
    elif status == False:
        return "false"


def equals_none_flipped(status):
    # expect: KNR001
    if None == status:
        return "none"
    elif status == 1:
        return "one"
    elif status == 2:
        return "two"


def equals_true_in_the_second_arm(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == True:
        return "true"
    elif status == 3:
        return "three"


def singletons_in_membership(status):
    # expect: KNR001
    if status in (1, None):
        return "one or none"
    elif status in [2, True]:
        return "two or true"
    elif status in {3, False}:
        return "three or false"


def comment_in_the_if_header(status):
    # expect: KNR001
    if (status == 1  # one
            or status == 2):
        return "low"
    elif status == 3:
        return "three"
    elif status == 4:
        return "four"


def comment_in_an_elif_header(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif (  # why two
        status == 2
    ):
        return "two"
    else:
        return "other"


def duplicate_int(status):
    # expect: KNR001
    if status == 1:
        return "first"
    elif status == 2:
        return "second"
    elif status == 1:
        return "never"


def duplicate_int_spelled_differently(status):
    # expect: KNR001
    if status == 1:
        return "first"
    elif status == 0x1:
        return "never"
    elif status == 3:
        return "third"


def duplicate_str_quotes(status):
    # expect: KNR001
    if status == "a":
        return "first"
    elif status == 'a':
        return "never"
    elif status == "b":
        return "third"


def duplicate_bytes(status):
    # expect: KNR001
    if status == b"a":
        return "first"
    elif status in (b"b", b"a"):
        return "never"
    elif status == b"c":
        return "third"


def duplicate_dotted_name(status):
    # expect: KNR001
    if status == Color.RED:
        return "first"
    elif status == Color.GREEN:
        return "second"
    elif status == Color.RED:
        return "never"


def duplicate_singleton(status):
    # expect: KNR001
    if status is None:
        return "first"
    elif status is None:
        return "never"
    elif status == 1:
        return "third"


def duplicate_inside_one_membership(status):
    # expect: KNR001
    if status in (1, 1):
        return "first"
    elif status == 2:
        return "second"
    elif status == 3:
        return "third"


def duplicate_inside_one_or(status):
    # expect: KNR001
    if status == 1 or status == 1:
        return "first"
    elif status == 2:
        return "second"
    elif status == 3:
        return "third"


def duplicate_between_membership_and_equality(status):
    # expect: KNR001
    if status in (1, 2):
        return "first"
    elif status == 3:
        return "second"
    elif status == 2:
        return "never"


def duplicate_and_equals_none(status):
    # expect: KNR001
    if status is None:
        return "first"
    elif status == None:
        return "never"
    elif status == 1:
        return "third"


# Not reported.


def single_if(status):
    # ok: one arm
    if status == 1:
        return "one"


def two_arms(status):
    # ok: two arms
    if status == 1:
        return "one"
    elif status == 2:
        return "two"


def if_and_else(status):
    # ok: two arms, the else counts
    if status == 1:
        return "one"
    else:
        return "other"


def subject_is_a_call(status):
    # ok: the subject is a call
    if get() == 1:
        return "one"
    elif get() == 2:
        return "two"
    elif get() == 3:
        return "three"


def subject_is_a_subscript(status):
    # ok: the subject is a subscript
    if status[0] == 1:
        return "one"
    elif status[0] == 2:
        return "two"
    elif status[0] == 3:
        return "three"


def subject_is_an_attribute_of_a_call(status):
    # ok: the root of the attribute chain is a call
    if get().real == 1:
        return "one"
    elif get().real == 2:
        return "two"
    elif get().real == 3:
        return "three"


def subjects_differ(status):
    # ok: the subject changes between arms
    if status == 1:
        return "one"
    elif OTHER == 2:
        return "two"
    elif status == 3:
        return "three"


def attribute_subject_differs(status):
    # ok: `status` and `status.real` are different subjects
    if status == 1:
        return "one"
    elif status.real == 2:
        return "two"
    elif status == 3:
        return "three"


def subjects_differ_inside_an_or(status):
    # ok: the subject changes inside an `or`
    if status == 1 or OTHER == 2:
        return "one or two"
    elif status == 3:
        return "three"
    elif status == 4:
        return "four"


def bare_name_value(status):
    # ok: `case LIMIT:` would be a capture pattern
    if status == 1:
        return "one"
    elif status == LIMIT:
        return "limit"
    elif status == 3:
        return "three"


def bare_name_value_in_the_first_arm(status):
    # ok: `case LIMIT:` would be a capture pattern
    if status == LIMIT:
        return "limit"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def bare_name_in_membership(status):
    # ok: a bare name inside the collection
    if status in (1, LIMIT):
        return "low"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def bare_name_on_both_sides(status):
    # ok: both operands are bare names
    if status == LIMIT:
        return "limit"
    elif status == OTHER:
        return "other"
    elif status == LIMIT:
        return "limit again"


def walrus_in_the_subject(status):
    # ok: a walrus in a condition
    if (value := status + 1) == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def walrus_in_the_value(status):
    # ok: a walrus in a condition
    if status == 1:
        return "one"
    elif status == (value := 2):
        return "two"
    elif status == 3:
        return "three"


def call_as_the_value(status):
    # ok: a call in a condition
    if status == 1:
        return "one"
    elif status == get():
        return "get"
    elif status == 3:
        return "three"


def call_in_an_or(status):
    # ok: a call in a condition
    if status == 1 or get():
        return "one or get"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def mixed_not_equal(status):
    # ok: `!=` is not supported
    if status == 1:
        return "one"
    elif status != 2:
        return "not two"
    elif status == 3:
        return "three"


def mixed_not_equal_in_the_first_arm(status):
    # ok: `!=` is not supported
    if status != 1:
        return "not one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def mixed_not_in(status):
    # ok: `not in` is not supported
    if status == 1:
        return "one"
    elif status not in (2, 3):
        return "neither"
    elif status == 4:
        return "four"


def unsupported_second_arm_of_four(status):
    # ok: only one arm fits before the first that does not, so no `case` besides `case _:`
    if status == 1:
        return "one"
    elif status == LIMIT:
        return "limit"
    elif status == 3:
        return "three"
    elif status == 4:
        return "four"


def mixed_less_than(status):
    # ok: `<` is not supported
    if status == 1:
        return "one"
    elif status < 3:
        return "small"
    elif status == 4:
        return "four"


def mixed_and(status):
    # ok: `and` is not supported
    if status == 1 and OTHER == 20:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def mixed_not(status):
    # ok: `not` is not supported
    if status == 1:
        return "one"
    elif not status == 2:
        return "not two"
    elif status == 3:
        return "three"


def mixed_chained_comparison(status):
    # ok: a comparison with two operators is not supported
    if status == 1:
        return "one"
    elif status == 2 == OTHER:
        return "two"
    elif status == 3:
        return "three"


def mixed_truthiness(status):
    # ok: a bare name is not a comparison
    if status == 1:
        return "one"
    elif status:
        return "truthy"
    elif status == 3:
        return "three"


def membership_in_a_name(status):
    # ok: the collection is not a display
    if status in ITEMS:
        return "items"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def membership_in_a_str(status):
    # ok: a string is not a collection of literals
    if status in "abc":
        return "abc"
    elif status == "d":
        return "d"
    elif status == "e":
        return "e"


def membership_in_bytes(status):
    # ok: bytes are not a collection of literals
    if status in b"abc":
        return "abc"
    elif status == b"d":
        return "d"
    elif status == b"e":
        return "e"


def membership_in_an_empty_tuple(status):
    # ok: an empty collection
    if status in ():
        return "never"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def membership_in_an_empty_list(status):
    # ok: an empty collection
    if status == 1:
        return "one"
    elif status in []:
        return "never"
    elif status == 3:
        return "three"


def membership_in_a_call(status):
    # ok: the collection is a call
    if status in range(3):
        return "range"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def membership_in_a_dotted_name(status):
    # ok: the collection is a dotted name
    if status in mod.Color:
        return "color"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def membership_in_a_dict(status):
    # ok: a dict display is not a tuple, list or set
    if status in {1: "a", 2: "b"}:
        return "dict"
    elif status == 3:
        return "three"
    elif status == 4:
        return "four"


def membership_with_a_nested_collection(status):
    # ok: a nested collection inside the collection
    if status in ((1, 2), 3):
        return "nested"
    elif status == 4:
        return "four"
    elif status == 5:
        return "five"


def membership_with_a_starred_item(status):
    # ok: a starred item inside the collection
    if status in (*ITEMS, 4):
        return "starred"
    elif status == 5:
        return "five"
    elif status == 6:
        return "six"


def membership_with_a_call_item(status):
    # ok: a call inside the collection
    if status in (1, get()):
        return "call"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def membership_in_a_parenthesised_value(status):
    # ok: `(1)` is an int, not a tuple
    if status in (1):
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def subject_on_the_right_of_membership(status):
    # ok: only the left operand of `in` is the subject
    if 1 in status:
        return "one"
    elif 2 in status:
        return "two"
    elif 3 in status:
        return "three"


def is_with_a_dotted_name(status):
    # ok: `is` only supports None, True and False
    if status is Color.RED:
        return "red"
    elif status is Color.GREEN:
        return "green"
    elif status is Color.BLUE:
        return "blue"


def unary_plus_value(status):
    # ok: `+1` is not a supported literal
    if status == +1:
        return "plus one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"


def f_string_value(status):
    # ok: an f-string is not a supported literal
    if status == f"a":
        return "a"
    elif status == "b":
        return "b"
    elif status == "c":
        return "c"


def tuple_value(status):
    # ok: a tuple is not a supported literal
    if status == (1, 2):
        return "pair"
    elif status == 3:
        return "three"
    elif status == 4:
        return "four"


def no_name_in_the_comparison(status):
    # ok: no operand is a name or an attribute chain
    if 1 == 1:
        return "one"
    elif 2 == 2:
        return "two"
    elif 3 == 3:
        return "three"


# Reported: what the bodies and the layout around a chain do to the fix.


def multi_line_string_body(status):
    # expect: KNR001
    if status == 1:
        text = """first
        second"""
        return text
    elif status == 2:
        return "two"
    else:
        return "other"


def line_continuation_body(status):
    # expect: KNR001
    if status == 1:
        total = 1 + \
            2
        return total
    elif status == 2:
        return "two"
    else:
        return "other"


def body_on_the_header_line(status):
    # expect: KNR001
    if status == 1: return "one"
    elif status == 2: return "two"
    else: return "other"


def comments_everywhere(status):
    # expect: KNR001
    if status == 1:  # one
        # inside the first body
        return "one"  # after the last statement of the first body
    # between the arms
    elif status == 2:  # two
        value = "two"

        return value
    # before the else
    else:  # anything else
        return "other"  # after the last statement of the chain


def body_with_a_nested_loop(status):
    # expect: KNR001
    if status == 1:
        total = 0
        for index in range(3):
            total += index
        return total
    elif status == 2:
        return "two"
    else:
        return "other"


def chain_that_is_the_whole_body_of_an_arm(status, kind):
    # expect: KNR001
    if status == 1:
        # expect: KNR001
        if kind == "a":
            return "one a"
        elif kind == "b":
            return "one b"
        else:
            return "one other"
    elif status == 2:
        return "two"
    else:
        return "other"


def chain_inside_a_for(items):
    results = []
    for status in items:
        # expect: KNR001
        if status == 1:
            results.append("one")
        elif status == 2:
            results.append("two")
        else:
            results.append("other")
    return results


def chain_inside_a_with(status):
    with open(__file__):
        # expect: KNR001
        if status == 1:
            return "one"
        elif status == 2:
            return "two"
        else:
            return "other"


def chain_inside_a_for_inside_a_with(items):
    results = []
    with open(__file__):
        for status in items:
            # expect: KNR001
            if status == 1:
                results.append("one")
            elif status == 2:
                results.append("two")
            else:
                results.append("other")
    return results


# Reported, safe fix: literals compared first whose type cannot answer for a subclass of the subject.


def flipped_literal_comparisons(status):
    # expect: KNR001
    if 1 == status:
        return "one"
    elif "a" == status:
        return "letter a"
    elif b"a" == status:
        return "byte a"
    elif -3 == status:
        return "minus three"


# Reported, display-only fix: a value compared first (or in a collection) may answer for a subclass of
# the subject, which `case` would not do.


def flipped_float_comparison(status):
    # expect: KNR001
    if 1.5 == status:
        return "one and a half"
    elif -2.5 == status:
        return "minus two and a half"
    elif 3 == status:
        return "three"


def flipped_complex_comparison(status):
    # expect: KNR001
    if 1j == status:
        return "i"
    elif -2j == status:
        return "minus two i"
    elif 3 == status:
        return "three"


def flipped_dotted_name(status):
    # expect: KNR001
    if Color.RED == status:
        return "red"
    elif mod.Color.GREEN == status:
        return "green"
    elif 3 == status:
        return "three"


def membership_with_a_float(status):
    # expect: KNR001
    if status in (1.5, 2):
        return "low"
    elif status in [3, -4.5]:
        return "middle"
    elif status in (5, 6):
        return "high"


def membership_with_a_complex(status):
    # expect: KNR001
    if status in (1j, 2):
        return "low"
    elif status in [3, -4j]:
        return "middle"
    elif status in (5, 6):
        return "high"


# Reported, safe fix: dotted values written in parentheses are the same `case` pattern as without them.


def parenthesised_dotted_values(status):
    # expect: KNR001
    if status == (Color).RED:
        return "red"
    elif status == (mod.Color).GREEN:
        return "green"
    elif status == mod.Color.BLUE:
        return "blue"
    else:
        return "other"


# Reported, safe fix: an attribute of an imported module. `sys` and `osp` are bound by `import` only.


def module_attribute_subject():
    # expect: KNR001
    if sys.platform == "linux":
        return "linux"
    elif sys.platform == "darwin":
        return "mac"
    elif sys.platform == "win32":
        return "windows"
    else:
        return "other"


def aliased_module_attribute_subject():
    # expect: KNR001
    if osp.sep == "/":
        return "slash"
    elif osp.sep == "\\":
        return "backslash"
    elif osp.sep in (":", ";"):
        return "other separator"


# Reported, unsafe fix: a subject that is an attribute chain. An attribute may be a property or a
# descriptor, and `match` reads it once where the chain reads it again in every arm. Only one attribute
# of a module bound by `import` only is proven.


def attribute_subject(obj):
    # expect: KNR001
    if obj.kind == "a":
        return "first"
    elif obj.kind == "b":
        return "second"
    elif obj.kind in ("c", "d"):
        return "third"


def deep_attribute_subject(obj):
    # expect: KNR001
    if obj.left.kind == 1:
        return "one"
    elif obj.left.kind == 2:
        return "two"
    elif obj.left.kind == 3:
        return "three"


def from_import_attribute_subject():
    # expect: KNR001
    if path.sep == "/":
        return "slash"
    elif path.sep == "\\":
        return "backslash"
    elif path.sep in (":", ";"):
        return "other separator"


def nested_module_attribute_subject():
    # expect: KNR001
    if sys.flags.optimize == 0:
        return "none"
    elif sys.flags.optimize == 1:
        return "one"
    elif sys.flags.optimize == 2:
        return "two"


# Reported, safe fix: partial chains. The first arms fit; they become `case` arms and the rest of the
# chain, from the first arm that does not fit, goes verbatim under `case _:`.


def partial_equals_true_in_the_last_arm(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == True:
        return "true"


def partial_equals_true_then_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == True:
        return "true"
    else:
        return "other"


def partial_equals_false_in_a_later_arm(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    elif status == False:
        return "false"
    else:
        return "other"


def partial_equals_none_flipped(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif None == status:
        return "none"
    else:
        return "other"


def partial_none_in_a_tuple_membership(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status in (3, None):
        return "three or none"
    else:
        return "other"


def partial_true_in_a_list_membership(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status in [3, True]:
        return "three or true"
    else:
        return "other"


def partial_set_membership(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status in {3, 4}:
        return "set"
    else:
        return "other"


def partial_float_in_a_membership(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status in (3, 4.5):
        return "three or four and a half"
    else:
        return "other"


def partial_complex_in_a_membership(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status in [3, 4j]:
        return "three or four i"
    else:
        return "other"


def partial_flipped_float_comparison(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif 1.5 == status:
        return "one and a half"
    else:
        return "other"


def partial_flipped_complex_comparison(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif 2j == status:
        return "two i"
    else:
        return "other"


def partial_bare_name_value_in_the_last_arm(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == OTHER:
        return "other"


def partial_bare_name_value_then_elif_and_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == LIMIT:
        return "limit"
    elif status == 4:
        return "four"
    else:
        return "other"


def partial_bare_name_value_flipped(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif LIMIT == status:
        return "limit"
    else:
        return "other"


def partial_bare_name_inside_a_membership(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status in (3, LIMIT):
        return "three or limit"
    else:
        return "other"


def partial_is_not_in_the_last_arm(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status is not None:
        return "something"


def partial_not_equal(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status != 3:
        return "not three"
    else:
        return "three"


def partial_different_subject(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif OTHER == 20:
        return "other is twenty"
    else:
        return "other"


def partial_call_value(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == get():
        return "get"
    else:
        return "other"


def partial_walrus_value(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == (value := 3):
        return "three"
    else:
        return "other"


def partial_isinstance(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif isinstance(status, str):
        return "str"
    else:
        return "other"


def partial_and(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3 and OTHER == 20:
        return "three"
    else:
        return "other"


def partial_after_or_in_and_is_arms(status):
    # expect: KNR001
    if status == 1 or status == 2:
        return "low"
    elif status in (3, 4):
        return "middle"
    elif status is None:
        return "none"
    elif status == LIMIT:
        return "limit"
    else:
        return "other"


def partial_remainder_with_elif_and_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == True:
        return "true"
    elif status == 4:
        return "four"
    elif status in (5, 6):
        return "five or six"
    else:
        return "other"


def partial_remainder_without_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == True:
        return "true"
    elif status == 4:
        return "four"


def partial_comment_in_a_remainder_header(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif (  # why not
        status == True
    ):
        return "true"
    else:
        return "other"


def partial_comments_in_the_remainder(status):
    # expect: KNR001
    if status == 1:  # one
        return "one"
    elif status == 2:  # two
        return "two"
    elif status == True:  # true
        # inside the remainder
        value = "true"

        return value
    # before the else
    else:  # anything else
        return "other"


def partial_chain_inside_a_for(items):
    results = []
    for status in items:
        # expect: KNR001
        if status == 1:
            results.append("one")
        elif status == 2:
            results.append("two")
        elif status == True:
            results.append("true")
        else:
            results.append("other")
    return results


# Reported, unsafe fix: partial chains whose prefix subject is an attribute chain.


def partial_attribute_subject(obj):
    # expect: KNR001
    if obj.kind == "a":
        return "first"
    elif obj.kind == "b":
        return "second"
    elif obj.kind == LIMIT:
        return "limit"
    else:
        return "other"


# Reported, display-only fix or no fix: partial chains whose prefix repeats a value, or whose text
# the fix cannot move safely.


def partial_duplicate_in_the_prefix(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 1:
        return "never"
    elif status == LIMIT:
        return "limit"
    else:
        return "other"


def partial_duplicate_in_the_remainder(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == None:
        return "none"
    elif status in (3, 1):
        return "never"
    else:
        return "other"


def partial_duplicate_inside_a_prefix_membership(status):
    # expect: KNR001
    if status in (1, 2):
        return "low"
    elif status == 3:
        return "three"
    elif status in (4, 2):
        return "never"
    elif status == True:
        return "true"


def partial_line_continuation_in_the_prefix(status):
    # expect: KNR001
    if status == 1:
        total = 1 + \
            2
        return total
    elif status == 2:
        return "two"
    elif status == LIMIT:
        return "limit"
    else:
        return "other"


def partial_line_continuation_in_the_remainder(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == LIMIT:
        total = 1 + \
            2
        return total
    else:
        return "other"


def partial_body_on_the_header_line_in_the_remainder(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == LIMIT: return "limit"
    else: return "other"


def partial_multi_line_string_in_the_remainder(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == LIMIT:
        text = """first
        second"""
        return text
    else:
        return "other"


def partial_multi_line_string_in_the_prefix(status):
    # expect: KNR001
    if status == 1:
        text = """first
        second"""
        return text
    elif status == 2:
        return "two"
    elif status == LIMIT:
        return "limit"
    else:
        return "other"


def partial_comment_in_a_prefix_header(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif (  # why two
        status == 2
    ):
        return "two"
    elif status == LIMIT:
        return "limit"
    else:
        return "other"


# Reported, safe fix: indentation made of tabs, or of a tab followed by spaces.


def tab_indented_chain(status):
	# expect: KNR001
	if status == 1:
		return "one"
	elif status == 2:
		return "two"
	else:
		return "other"


def tab_then_spaces_indented_chain(status):
	# expect: KNR001
	if status == 1:
	    return "one"
	elif status == 2:
	    return "two"
	else:
	    return "other"


def tab_indented_chain_with_a_comment_at_column_zero(status):
	# expect: KNR001
	if status == 1:
# a comment that starts at column 0
		return "one"
	elif status == 2:
		return "two"
	else:
		return "other"


# Reported, no fix: a form feed in the indentation of a body line, and a body line that does not
# start with the indentation of the `if`.


def form_feed_in_a_body_line(status):
    # expect: KNR001
    if status == 1:
        result = "one"
        result += "!"
        return result
    elif status == 2:
        return "two"
    else:
        return "other"


def bracket_continuation_at_column_zero(status):
    # expect: KNR001
    if status == 1:
        return [
"one",
        ]
    elif status == 2:
        return "two"
    else:
        return "other"


def isinstance_then_equality(status):
    # ok: mixes isinstance and comparison arms
    if isinstance(status, int):
        return "int"
    elif status == "a":
        return "a"
    elif status == "b":
        return "b"


def isinstance_arms_around_is_none(status):
    # ok: an `is None` arm between two isinstance arms, so neither rule has a prefix of two arms
    if isinstance(status, int):
        return "int"
    elif status is None:
        return "none"
    elif isinstance(status, str):
        return "str"
