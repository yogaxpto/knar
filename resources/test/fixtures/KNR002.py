"""Cases for KNR002 (isinstance-chain-to-match).

The line directly above the `if` of a chain says what knar does with it: `# expect: KNR002` means
the chain is reported, `# ok: <reason>` means it is not. Every case is a top-level function; its
arms return distinct values.

The module binds no `isinstance`, has no star import and binds only one builtin type name,
`frozenset`, which only the shadowed-builtin case uses. Uncalled functions patch `builtins` under
six class names only (last section). The section a chain sits in tells which fix it gets.
"""

import builtins
import collections.abc
import numbers
import os.path as osp
import sys
from numbers import Number
from os import path

NUMBERS = (int, float)
IntOrStr = int | str
PAIR = (0, int)
ONE_CLASS = (int,)
TYPES = (int, str)

frozenset = tuple


class Shape:
    pass


class Circle(Shape):
    pass


class Point:
    pass


try:

    class Guarded:
        pass

except ImportError:
    pass


class Meta(type):
    pass


class WithMeta(metaclass=Meta):
    pass


def identity(cls):
    return cls


@identity
class Decorated:
    pass


class Twice:
    pass


class Twice:
    pass


class Configured:
    pass


def configure(Configured):
    return Configured


class Reassigned:
    pass


Reassigned = Reassigned


def get():
    return 1


# Reported, safe fix: builtin types and safe classes.


def one_class_per_arm(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def one_class_per_arm_with_else(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def tuples(value):
    # expect: KNR002
    if isinstance(value, (int, float)):
        return "number"
    elif isinstance(value, (str, bytes)):
        return "text"
    elif isinstance(value, list):
        return "list"
    else:
        return "other"


def one_item_tuple(value):
    # expect: KNR002
    if isinstance(value, (int,)):
        return "int"
    elif isinstance(value, (str,)):
        return "str"
    elif isinstance(value, (float,)):
        return "float"


def or_of_isinstance_calls(value):
    # expect: KNR002
    if isinstance(value, int) or isinstance(value, float):
        return "number"
    elif isinstance(value, str) or isinstance(value, bytes) or isinstance(value, bytearray):
        return "text"
    elif isinstance(value, list):
        return "list"


def or_of_tuples(value):
    # expect: KNR002
    if isinstance(value, (int, float)) or isinstance(value, (complex, bool)):
        return "number"
    elif isinstance(value, (str, bytes)) or isinstance(value, bytearray):
        return "text"
    else:
        return "other"


def many_arms(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"
    elif isinstance(value, bytes):
        return "bytes"
    elif isinstance(value, list):
        return "list"
    elif isinstance(value, dict):
        return "dict"
    elif isinstance(value, set):
        return "set"
    else:
        return "other"


def builtin_type_names(value):
    # expect: KNR002
    if isinstance(value, complex):
        return "complex"
    elif isinstance(value, bytearray):
        return "bytearray"
    elif isinstance(value, type):
        return "type"
    elif isinstance(value, tuple):
        return "tuple"


def bool_before_int(value):
    # expect: KNR002
    if isinstance(value, bool):
        return "bool"
    elif isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"


def object_last(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, object):
        return "object"


def safe_classes(value):
    # expect: KNR002
    if isinstance(value, Circle):
        return "circle"
    elif isinstance(value, Shape):
        return "shape"
    elif isinstance(value, Point):
        return "point"
    else:
        return "other"


def safe_class_defined_in_a_try(value):
    # expect: KNR002
    if isinstance(value, Guarded):
        return "guarded"
    elif isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"


def safe_class_first_in_a_tuple(value):
    # expect: KNR002
    if isinstance(value, (Shape, int)):
        return "shape or int"
    elif isinstance(value, (Point, str, bytes)):
        return "point or text"
    else:
        return "other"


def safe_classes_in_an_or(value):
    # expect: KNR002
    if isinstance(value, int) or isinstance(value, Shape):
        return "int or shape"
    elif isinstance(value, str) or isinstance(value, Point):
        return "str or point"
    else:
        return "other"


class Describer:
    def describe(self, value):
        # expect: KNR002
        if isinstance(value, int):
            return "int"
        elif isinstance(value, str):
            return "str"
        else:
            return "other"


def comment_line_in_a_body(value):
    # expect: KNR002
    if isinstance(value, int):
        # an int
        return "int"
    elif isinstance(value, str):
        # a str
        return "str"
    else:
        return "other"


def comments_everywhere(value):
    # expect: KNR002
    if isinstance(value, int):  # int
        # inside the first body
        return "int"  # after the last statement of the first body
    # between the arms
    elif isinstance(value, str):  # str
        text = "str"

        return text
    # before the else
    else:  # anything else
        return "other"  # after the last statement of the chain


def body_with_a_nested_loop(value):
    # expect: KNR002
    if isinstance(value, int):
        total = 0
        for index in range(3):
            total += index
        return total
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def nested_chains(value, other):
    # expect: KNR002
    if isinstance(value, int):
        # expect: KNR002
        if isinstance(other, int):
            return "int int"
        elif isinstance(other, str):
            return "int str"
        elif isinstance(other, float):
            return "int float"
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def chain_in_the_else_branch(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    else:
        # expect: KNR002
        if isinstance(value, float):
            return "float"
        elif isinstance(value, bytes):
            return "bytes"
        elif isinstance(value, list):
            return "list"


def nested_short_chain(value):
    # expect: KNR002
    if isinstance(value, int):
        # ok: two arms
        if isinstance(value, bool):
            return "int bool"
        elif isinstance(value, str):
            return "int str"
    elif isinstance(value, float):
        return "float"
    elif isinstance(value, str):
        return "str"


def chain_inside_a_for(items):
    results = []
    for value in items:
        # expect: KNR002
        if isinstance(value, int):
            results.append("int")
        elif isinstance(value, str):
            results.append("str")
        else:
            results.append("other")
    return results


def chain_inside_a_with(value):
    with open(__file__):
        # expect: KNR002
        if isinstance(value, int):
            return "int"
        elif isinstance(value, str):
            return "str"
        else:
            return "other"


def tab_indented_chain(value):
	# expect: KNR002
	if isinstance(value, int):
		return "int"
	elif isinstance(value, (str, bytes)):
		return "text"
	else:
		return "other"


def tab_then_spaces_indented_chain(value):
	# expect: KNR002
	if isinstance(value, int):
	    return "int"
	elif isinstance(value, str):
	    return "str"
	else:
	    return "other"


def module_attribute_subject():
    # expect: KNR002
    if isinstance(sys.argv, list):
        return "list"
    elif isinstance(sys.argv, tuple):
        return "tuple"
    elif isinstance(sys.argv, dict):
        return "dict"


def aliased_module_attribute_subject():
    # expect: KNR002
    if isinstance(osp.sep, int):
        return "int"
    elif isinstance(osp.sep, str):
        return "str"
    elif isinstance(osp.sep, bytes):
        return "bytes"


# Reported, unsafe fix: a name that may not be a class, or that may not exist yet, or a subject that is an
# attribute chain (a property or a descriptor, read again in every arm of the chain, once by `match`).


def module_constant_tuple(value):
    # expect: KNR002
    if isinstance(value, NUMBERS):
        return "number"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def alias_of_a_union(value):
    # expect: KNR002
    if isinstance(value, IntOrStr):
        return "int or str"
    elif isinstance(value, float):
        return "float"
    else:
        return "other"


def imported_name(value):
    # expect: KNR002
    if isinstance(value, Number):
        return "number"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def dotted_name(value):
    # expect: KNR002
    if isinstance(value, numbers.Number):
        return "number"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def deep_dotted_name(value):
    # expect: KNR002
    if isinstance(value, collections.abc.Mapping):
        return "mapping"
    elif isinstance(value, collections.abc.Sequence):
        return "sequence"
    elif isinstance(value, str):
        return "str"


def parenthesised_dotted_name(value):
    # expect: KNR002
    if isinstance(value, (numbers).Number):
        return "number"
    elif isinstance(value, (collections.abc).Mapping):
        return "mapping"
    else:
        return "other"


def dotted_name_in_a_tuple(value):
    # expect: KNR002
    if isinstance(value, (numbers.Number, int)):
        return "number"
    elif isinstance(value, (str, bytes)):
        return "text"
    else:
        return "other"


def shadowed_builtin(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, frozenset):
        return "frozenset"
    else:
        return "other"


def decorated_class(value):
    # expect: KNR002
    if isinstance(value, Decorated):
        return "decorated"
    elif isinstance(value, int):
        return "int"
    else:
        return "other"


def class_with_a_metaclass(value):
    # expect: KNR002
    if isinstance(value, WithMeta):
        return "with meta"
    elif isinstance(value, int):
        return "int"
    else:
        return "other"


def class_bound_twice(value):
    # expect: KNR002
    if isinstance(value, Twice):
        return "twice"
    elif isinstance(value, int):
        return "int"
    else:
        return "other"


def class_rebound_by_a_parameter(value):
    # expect: KNR002
    if isinstance(value, Configured):
        return "configured"
    elif isinstance(value, int):
        return "int"
    else:
        return "other"


def class_rebound_by_an_assignment(value):
    # expect: KNR002
    if isinstance(value, Reassigned):
        return "reassigned"
    elif isinstance(value, int):
        return "int"
    else:
        return "other"


def class_defined_in_a_function(value):
    class Local:
        pass

    # expect: KNR002
    if isinstance(value, Local):
        return "local"
    elif isinstance(value, int):
        return "int"
    else:
        return "other"


def safe_class_second_in_a_tuple(value):
    # expect: KNR002
    if isinstance(value, (int, Shape)):
        return "int or shape"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def safe_and_unsafe_names_in_one_chain(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, Circle):
        return "circle"
    elif isinstance(value, numbers.Number):
        return "number"
    else:
        return "other"


def unsafe_chain_nested_in_a_safe_arm(value, other):
    # expect: KNR002
    if isinstance(value, int):
        # expect: KNR002
        if isinstance(other, numbers.Number):
            return "int number"
        elif isinstance(other, str):
            return "int str"
        else:
            return "int other"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def attribute_subject(obj):
    # expect: KNR002
    if isinstance(obj.kind, int):
        return "int"
    elif isinstance(obj.kind, str):
        return "str"
    elif isinstance(obj.kind, (list, tuple)):
        return "sequence"


def deep_attribute_subject(obj):
    # expect: KNR002
    if isinstance(obj.left.kind, int):
        return "int"
    elif isinstance(obj.left.kind, str):
        return "str"
    else:
        return "other"


def parenthesised_attribute_subject(obj):
    # expect: KNR002
    if isinstance((obj).kind, int):
        return "int"
    elif isinstance(obj.kind, str):
        return "str"
    elif isinstance((obj.kind), float):
        return "float"


def from_import_attribute_subject():
    # expect: KNR002
    if isinstance(path.sep, int):
        return "int"
    elif isinstance(path.sep, str):
        return "str"
    elif isinstance(path.sep, bytes):
        return "bytes"


def nested_module_attribute_subject():
    # expect: KNR002
    if isinstance(sys.flags.optimize, str):
        return "str"
    elif isinstance(sys.flags.optimize, int):
        return "int"
    elif isinstance(sys.flags.optimize, float):
        return "float"


# Reported, display-only fix: the rewrite is exact, but the shape is left for review.


def line_continuation_body(value):
    # expect: KNR002
    if isinstance(value, int):
        total = 1 + \
            2
        return f"int {total}"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def body_on_the_header_line(value):
    # expect: KNR002
    if isinstance(value, int): return "int"
    elif isinstance(value, str): return "str"
    else: return "other"


# Reported, no fix: the rewrite cannot be written exactly.


def comment_in_the_if_header(value):
    # expect: KNR002
    if (isinstance(value, int)  # int
            or isinstance(value, float)):
        return "number"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, bytes):
        return "bytes"


def comment_in_an_elif_header(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif (  # why str
        isinstance(value, str)
    ):
        return "str"
    else:
        return "other"


def multi_line_string_body(value):
    # expect: KNR002
    if isinstance(value, int):
        text = """first
        second"""
        return text
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def form_feed_in_a_body_line(value):
    # expect: KNR002
    if isinstance(value, int):
        result = "int"
        result += "!"
        return result
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def bracket_continuation_at_column_zero(value):
    # expect: KNR002
    if isinstance(value, int):
        return [
"int",
        ]
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


# Reported, safe fix: partial chains. The first arms are `isinstance` checks on one subject and a
# later arm is not: the fix converts the first arms and keeps the rest of the chain under `case _:`.
# Every case is named `partial_*`.


def partial_keyword_argument(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, classinfo=float):
        return "float"


def partial_one_argument(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value):
        return "one argument"


def partial_three_arguments(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float, bytes):
        return "three arguments"


def partial_union_in_the_last_arm(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, float):
        return "float"
    elif isinstance(value, bytes | str):
        return "bytes or str"


def partial_negated_isinstance(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif not isinstance(value, float):
        return "not float"


def partial_isinstance_and_a_condition(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float) and value:
        return "non-zero float"


def partial_isinstance_or_a_condition(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float) or value:
        return "float or truthy"


def partial_truthiness_arm(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value:
        return "truthy"


def partial_subject_differs(value, other):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(other, float):
        return "other float"


def partial_isinstance_then_is_none(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        return "none"


def partial_isinstance_then_equality(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value == "a":
        return "a"


def partial_isinstance_then_membership(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value in ("a", "b"):
        return "a or b"


def partial_rest_with_an_else(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        return "none"
    else:
        return "other"


def partial_long_prefix(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"
    elif isinstance(value, bytes):
        return "bytes"
    elif isinstance(value, list):
        return "list"
    elif value is None:
        return "none"
    else:
        return "other"


def partial_tuples_and_ors_in_the_prefix(value):
    # expect: KNR002
    if isinstance(value, (int, float)):
        return "number"
    elif isinstance(value, str) or isinstance(value, bytes):
        return "text"
    elif value is None:
        return "none"
    else:
        return "other"


def partial_isinstance_arms_in_the_rest(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        return "none"
    elif isinstance(value, float):
        return "float"
    elif isinstance(value, bytes):
        return "bytes"
    else:
        return "other"


def partial_unsafe_class_in_the_rest(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        return "none"
    elif isinstance(value, Number):
        return "number"
    elif isinstance(value, numbers.Number):
        return "dotted number"
    else:
        return "other"


def partial_shadowed_builtin_in_the_rest(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        return "none"
    elif isinstance(value, frozenset):
        return "frozenset"


def partial_safe_classes(value):
    # expect: KNR002
    if isinstance(value, Circle):
        return "circle"
    elif isinstance(value, Shape):
        return "shape"
    elif value is None:
        return "none"
    else:
        return "other"


def partial_comments_in_the_rest(value):
    # expect: KNR002
    if isinstance(value, int):  # int
        # inside the first body
        return "int"
    # between the arms
    elif isinstance(value, str):  # str
        return "str"
    # before the rest
    elif value is None:  # why none
        # inside the rest
        return "none"  # after its last statement
    else:  # anything else
        return "other"


def partial_comment_inside_a_header_of_the_rest(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif (  # why none
        value is None
    ):
        return "none"
    else:
        return "other"


def partial_body_with_a_nested_loop_in_the_rest(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        total = 0
        for index in range(3):
            total += index
        return total
    else:
        return "other"


def partial_tab_indented_chain(value):
	# expect: KNR002
	if isinstance(value, int):
		return "int"
	elif isinstance(value, str):
		return "str"
	elif value is None:
		return "none"
	else:
		return "other"


# Reported, unsafe fix: partial chains whose first arms name a class that may not be one.


def partial_dotted_name_in_the_prefix(value):
    # expect: KNR002
    if isinstance(value, numbers.Number):
        return "number"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        return "none"


def partial_imported_name_in_the_prefix(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, Number):
        return "number"
    elif value is None:
        return "none"
    else:
        return "other"


def partial_shadowed_builtin_in_the_prefix(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, frozenset):
        return "frozenset"
    elif not isinstance(value, float):
        return "not float"


def partial_safe_class_second_in_a_tuple(value):
    # expect: KNR002
    if isinstance(value, (int, Shape)):
        return "int or shape"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        return "none"
    else:
        return "other"


def partial_attribute_subject(obj):
    # expect: KNR002
    if isinstance(obj.kind, int):
        return "int"
    elif isinstance(obj.kind, str):
        return "str"
    elif obj.kind is None:
        return "none"
    else:
        return "other"


# Reported, display-only fix: partial chains whose text moves a body on a header line or a line
# continuation.


def partial_body_on_a_header_line_of_the_prefix(value):
    # expect: KNR002
    if isinstance(value, int): return "int"
    elif isinstance(value, str): return "str"
    elif value is None:
        return "none"
    else:
        return "other"


def partial_body_on_a_header_line_of_the_rest(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value is None: return "none"
    else:
        return "other"


def partial_line_continuation_body_in_the_rest(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        total = 1 + \
            2
        return f"none {total}"
    else:
        return "other"


# Reported, no fix: partial chains whose rewrite cannot be written exactly.


def partial_comment_in_a_header_of_the_prefix(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif (  # why str
        isinstance(value, str)
    ):
        return "str"
    elif value is None:
        return "none"
    else:
        return "other"


def partial_multi_line_string_in_a_body_of_the_prefix(value):
    # expect: KNR002
    if isinstance(value, int):
        text = """first
        second"""
        return text
    elif isinstance(value, str):
        return "str"
    elif value is None:
        return "none"
    else:
        return "other"


def partial_multi_line_string_in_a_body_of_the_rest(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif value is None:
        text = """first
        second"""
        return text
    else:
        return "other"


# Not reported: too short.


def prefix_of_one_arm(value):
    # ok: a prefix of one arm and the rest make two arms
    if isinstance(value, int):
        return "int"
    elif value is None:
        return "none"
    else:
        return "other"


def single_if(value):
    # ok: one arm
    if isinstance(value, int):
        return "int"


def two_arms(value):
    # ok: two arms
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"


def if_and_else(value):
    # ok: two arms, the else counts
    if isinstance(value, int):
        return "int"
    else:
        return "other"


# Not reported: `isinstance` called another way.


def starred_arguments(value):
    # ok: a starred argument
    if isinstance(value, int):
        return "int"
    elif isinstance(*PAIR):
        return "pair"
    elif isinstance(value, str):
        return "str"


def starred_class_argument(value):
    # ok: a starred second argument
    if isinstance(value, *ONE_CLASS):
        return "one class"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def builtins_isinstance(value):
    # ok: `builtins.isinstance` is an attribute call
    if builtins.isinstance(value, int):
        return "int"
    elif builtins.isinstance(value, str):
        return "str"
    elif builtins.isinstance(value, float):
        return "float"


def builtins_isinstance_in_one_arm(value):
    # ok: `builtins.isinstance` in one arm
    if isinstance(value, int):
        return "int"
    elif builtins.isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


# Not reported: the subject.


def subjects_differ(value, other):
    # ok: the subject changes between arms
    if isinstance(value, int):
        return "int"
    elif isinstance(other, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def attribute_subject_differs(obj):
    # ok: `obj` and `obj.kind` are different subjects
    if isinstance(obj, int):
        return "int"
    elif isinstance(obj.kind, str):
        return "str"
    elif isinstance(obj, float):
        return "float"


def subjects_differ_inside_an_or(value, other):
    # ok: the subject changes inside an `or`
    if isinstance(value, int) or isinstance(other, int):
        return "int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def subject_is_a_call(value):
    # ok: the subject is a call
    if isinstance(get(), int):
        return "int"
    elif isinstance(get(), str):
        return "str"
    elif isinstance(get(), float):
        return "float"


def subject_is_a_subscript(value):
    # ok: the subject is a subscript
    if isinstance(value[0], int):
        return "int"
    elif isinstance(value[0], str):
        return "str"
    elif isinstance(value[0], float):
        return "float"


def subject_is_an_attribute_of_a_call(value):
    # ok: the root of the attribute chain is a call
    if isinstance(get().real, int):
        return "int"
    elif isinstance(get().real, str):
        return "str"
    elif isinstance(get().real, float):
        return "float"


# Not reported: the second argument.


def class_is_a_call(value):
    # ok: `type(None)` is a call
    if isinstance(value, int):
        return "int"
    elif isinstance(value, type(None)):
        return "none"
    elif isinstance(value, str):
        return "str"


def class_is_a_subscript(value):
    # ok: a subscript is not a name
    if isinstance(value, TYPES[0]):
        return "first type"
    elif isinstance(value, TYPES[1]):
        return "second type"
    elif isinstance(value, float):
        return "float"


def tuple_with_a_starred_item(value):
    # ok: a starred item in the tuple
    if isinstance(value, (int, *TYPES)):
        return "int or types"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def tuple_with_a_call_item(value):
    # ok: a call in the tuple
    if isinstance(value, (int, type(None))):
        return "int or none"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def nested_tuple(value):
    # ok: a nested tuple
    if isinstance(value, (int, (str, bytes))):
        return "int or text"
    elif isinstance(value, float):
        return "float"
    elif isinstance(value, list):
        return "list"


def empty_tuple(value):
    # ok: an empty tuple has no class pattern
    if isinstance(value, ()):
        return "never"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def union_as_the_class(value):
    # ok: `int | str` is not a class pattern
    if isinstance(value, int | str):
        return "int or str"
    elif isinstance(value, float):
        return "float"
    elif isinstance(value, list):
        return "list"


# Not reported: other conditions.


def negated_isinstance(value):
    # ok: `not` has no class pattern
    if not isinstance(value, int):
        return "not int"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def isinstance_and_a_condition(value):
    # ok: `and` has no class pattern
    if isinstance(value, str) and value:
        return "non-empty str"
    elif isinstance(value, int):
        return "int"
    elif isinstance(value, float):
        return "float"


def isinstance_or_a_condition(value):
    # ok: an `or` operand that is not an `isinstance` call
    if isinstance(value, int) or value:
        return "int or truthy"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


def truthiness_arm(value):
    # ok: a bare name is not an `isinstance` call
    if isinstance(value, int):
        return "int"
    elif value:
        return "truthy"
    elif isinstance(value, str):
        return "str"


# Not reported: a chain that mixes `isinstance` arms with the comparisons of KNR001.


def isinstance_then_equality(value):
    # ok: mixes isinstance and comparison arms
    if isinstance(value, int):
        return "int"
    elif value == "a":
        return "a"
    elif value == "b":
        return "b"


def equality_then_isinstance(value):
    # ok: mixes isinstance and comparison arms
    if value == "a":
        return "a"
    elif isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"


def isinstance_then_membership(value):
    # ok: mixes isinstance and comparison arms
    if isinstance(value, int):
        return "int"
    elif value in ("a", "b"):
        return "a or b"
    elif isinstance(value, str):
        return "str"


def isinstance_or_equality_in_one_condition(value):
    # ok: mixes isinstance and comparison arms
    if isinstance(value, int) or value == "a":
        return "int or a"
    elif isinstance(value, str):
        return "str"
    elif isinstance(value, float):
        return "float"


# Reported, unsafe fix: a class of the module that a store on `builtins` also binds. Each store sits
# in a function nothing calls, so nothing runs on import.


class Square:
    pass


class Triangle:
    pass


class Hexagon:
    pass


class Pentagon:
    pass


class Rhombus:
    pass


class Ellipse:
    pass


def patch_through_the_builtins_dict():
    __builtins__["Square"] = None


def patch_through_the_module_dict():
    builtins.__dict__["Triangle"] = None


def patch_through_vars():
    vars(builtins)["Hexagon"] = None


def patch_through_an_alias_attribute():
    alias = builtins
    alias.Pentagon = None


def patch_through_an_alias_namespace():
    namespace = vars(builtins)
    namespace["Rhombus"] = None


def patch_through_setattr():
    setattr(builtins, "Ellipse", None)


def class_named_in_a_builtins_dict_store(value):
    # expect: KNR002
    if isinstance(value, Square):
        return "square"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def class_named_in_a_module_dict_store(value):
    # expect: KNR002
    if isinstance(value, Triangle):
        return "triangle"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def class_named_in_a_vars_store(value):
    # expect: KNR002
    if isinstance(value, Hexagon):
        return "hexagon"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def class_named_in_an_alias_attribute_store(value):
    # expect: KNR002
    if isinstance(value, Pentagon):
        return "pentagon"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def class_named_in_an_alias_namespace_store(value):
    # expect: KNR002
    if isinstance(value, Rhombus):
        return "rhombus"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"


def class_named_in_a_setattr_call(value):
    # expect: KNR002
    if isinstance(value, Ellipse):
        return "ellipse"
    elif isinstance(value, str):
        return "str"
    else:
        return "other"
