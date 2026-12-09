"""Cases for KNR001 (if-chain-to-match) on a target below Python 3.10: the dict dispatch.

The line directly above the `if` of a chain says what knar does with it when the target version
is 3.8 or 3.9: `# expect: KNR001` means the chain is reported, with an unsafe dict dispatch fix,
`# ok: <reason>` means it is not reported at all (there is no fix to suggest).
Every case is a top-level function whose result shows which arm ran: the arms of a chain that
returns return distinct non-literal values, and the arms of a chain of expression statements
append to a list that the function returns.

This file must stay valid Python 3.8.
"""

import enum
import types

ITEMS = [1, 2, 3]
LIMIT = 10
TABLE = {1: "a", 2: "b"}


class Color(enum.Enum):
    RED = 1
    GREEN = 2
    BLUE = 3


class Alias(enum.Enum):
    ONE = 1
    UNO = 1
    TWO = 2
    THREE = 3


mod = types.SimpleNamespace(Color=Color)


def tag(name, value=None):
    return (name, value)


# Reported: the example of the guide.


def guide_example(status):
    calls = []
    # expect: KNR001
    if status == 200:
        calls.append("ok")
    elif status == 404 or status == 410:
        calls.append("missing")
    elif status in (500, 502, 503):
        calls.append("retry")
    else:
        calls.append(("fail", status))
    return calls


# Reported: chains of expression statements.


def expression_chain_without_else(status):
    calls = []
    # expect: KNR001
    if status == 1:
        calls.append("one")
    elif status == 2:
        calls.append("two")
    elif status == 3:
        calls.append("three")
    return calls


def expression_chain_with_else(status):
    calls = []
    # expect: KNR001
    if status == 1:
        calls.append("one")
    elif status == 2:
        calls.append("two")
    else:
        calls.append("other")
    return calls


def expression_chain_on_an_attribute(obj):
    calls = []
    # expect: KNR001
    if obj.kind == "a":
        calls.append("first")
    elif obj.kind == "b":
        calls.append("second")
    elif obj.kind in ("c", "d"):
        calls.append("third")
    return calls


def expression_chain_on_a_deep_attribute(obj):
    calls = []
    # expect: KNR001
    if obj.left.kind == 1:
        calls.append("one")
    elif obj.left.kind == 2:
        calls.append("two")
    elif obj.left.kind == 3:
        calls.append("three")
    else:
        calls.append("other")
    return calls


def expression_chain_in_a_loop(status):
    calls = []
    for item in ITEMS:
        # expect: KNR001
        if status == 1:
            calls.append(("one", item))
        elif status == 2:
            calls.append(("two", item))
        elif status == 3:
            calls.append(("three", item))
        else:
            calls.append(("other", item))
    return calls


# Reported: chains of returns with an else.


def return_chain_with_else(status):
    # expect: KNR001
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def many_arms(status):
    # expect: KNR001
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    elif status == 4:
        return tag("four", status)
    elif status == 5:
        return tag("five", status)
    elif status == 6:
        return tag("six", status)
    elif status == 7:
        return tag("seven", status)
    else:
        return tag("other", status)


def str_keys(status):
    # expect: KNR001
    if status == "a":
        return tag("first", status)
    elif status == "b":
        return tag("second", status)
    elif status == "c" "d":
        return tag("third", status)
    else:
        return tag("other", status)


def bytes_keys(status):
    # expect: KNR001
    if status == b"a":
        return tag("first", status)
    elif status == b"b":
        return tag("second", status)
    elif status == b"c":
        return tag("third", status)
    else:
        return tag("other", status)


def negative_number_keys(status):
    # expect: KNR001
    if status == -1:
        return tag("minus one", status)
    elif status == -2:
        return tag("minus two", status)
    elif status == -3:
        return tag("minus three", status)
    else:
        return tag("other", status)


def float_keys(status):
    # expect: KNR001
    if status == 1.5:
        return tag("one and a half", status)
    elif status == -2.5:
        return tag("minus two and a half", status)
    elif status == 0.25:
        return tag("a quarter", status)
    else:
        return tag("other", status)


def keys_of_different_types(status):
    # expect: KNR001
    if status == 1:
        return tag("int", status)
    elif status == "1":
        return tag("str", status)
    elif status == b"1":
        return tag("bytes", status)
    elif status == 1.5:
        return tag("float", status)
    else:
        return tag("other", status)


def dotted_name_keys(status):
    # expect: KNR001
    if status == Color.RED:
        return tag("red", status)
    elif status == Color.GREEN:
        return tag("green", status)
    elif status == mod.Color.BLUE:
        return tag("blue", status)
    else:
        return tag("other", status)


def enum_aliases_the_first_arm_wins(status):
    # expect: KNR001
    if status == Alias.ONE:
        return tag("one", status)
    elif status == Alias.UNO:
        return tag("uno", status)
    elif status == Alias.TWO:
        return tag("two", status)
    else:
        return tag("other", status)


def in_tuple(status):
    # expect: KNR001
    if status in (1, 2):
        return tag("low", status)
    elif status in (3, 4):
        return tag("middle", status)
    elif status in (5, 6):
        return tag("high", status)
    else:
        return tag("other", status)


def in_list(status):
    # expect: KNR001
    if status in [1, 2]:
        return tag("low", status)
    elif status in ["a", "b"]:
        return tag("letters", status)
    elif status in [-3, -4]:
        return tag("negative", status)
    else:
        return tag("other", status)


def or_of_comparisons(status):
    # expect: KNR001
    if status == 1 or status == 2:
        return tag("low", status)
    elif status == 3 or status == 4 or status == 5:
        return tag("middle", status)
    elif status == 6 or status in (7, 8):
        return tag("high", status)
    else:
        return tag("other", status)


def flipped_comparisons(status):
    # expect: KNR001
    if 1 == status:
        return tag("one", status)
    elif "a" == status:
        return tag("letter a", status)
    elif b"a" == status:
        return tag("byte a", status)
    elif -3 == status:
        return tag("minus three", status)
    else:
        return tag("other", status)


def return_chain_on_an_attribute(obj):
    # expect: KNR001
    if obj.kind == "a":
        return tag("first", obj.kind)
    elif obj.kind == "b":
        return tag("second", obj.kind)
    elif obj.kind in ("c", "d"):
        return tag("third", obj.kind)
    else:
        return tag("other", obj.kind)


def bodies_that_are_not_simple_calls(status):
    # expect: KNR001
    if status == 1:
        return tag("one", status) if status else None
    elif status == 2:
        return [tag("two", index) for index in ITEMS]
    elif status == 3:
        return {"three": status, "items": ITEMS}
    else:
        return [status, LIMIT]


def tuple_bodies(status):
    # expect: KNR001
    if status == 1:
        return "one", status
    elif status == 2:
        return *ITEMS, status
    elif status == 3:
        return (tag("three", status), LIMIT)
    else:
        return status, LIMIT


def literal_arms_with_a_call_in_the_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return 2.5
    elif status == 3:
        return b"three"
    else:
        return tag("other", status)


def literal_arms_with_a_subscript_in_the_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    else:
        return TABLE[status]


def literal_arms_with_arithmetic_on_a_name_in_the_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    else:
        return status + 1


def literal_returns_on_in_arms(status):
    # expect: KNR001
    if status in (1, 2):
        return "low"
    elif status in (3, 4):
        return "middle"
    elif status in (5, 6):
        return "high"
    else:
        return "other"


def literal_returns_on_or_arms(status):
    # expect: KNR001
    if status == 1 or status == 2:
        return "low"
    elif status == 3 or status == 4:
        return "middle"
    elif status == 5:
        return "high"
    else:
        return "other"


def literal_returns_on_an_attribute(obj):
    # expect: KNR001
    if obj.kind == "a":
        return 1
    elif obj.kind == "b":
        return 2
    elif obj.kind == "c":
        return 3
    else:
        return 4


def literal_returns_on_dotted_name_keys(status):
    # expect: KNR001
    if status == Color.RED:
        return "red"
    elif status == Color.GREEN:
        return "green"
    elif status == Color.BLUE:
        return "blue"
    else:
        return "other"


def literal_returns_on_flipped_comparisons(status):
    # expect: KNR001
    if 1 == status:
        return "one"
    elif 2 == status:
        return "two"
    elif 3 == status:
        return "three"
    else:
        return "other"


def two_literal_arms_with_a_literal_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    else:
        return "other"


def two_name_arms_with_a_name_else(status):
    # expect: KNR001
    if status == 1:
        return LIMIT
    elif status == 2:
        return Color.RED
    else:
        return ITEMS


def mixed_literal_and_call_returns(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return "three"
    else:
        return "other"


def str_literal_arms_with_a_call_in_the_else(status):
    # expect: KNR001
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    else:
        return tag("other", status)


def chain_in_a_nested_function(status):
    def inner(value):
        # expect: KNR001
        if value == 1:
            return tag("one", value)
        elif value == 2:
            return tag("two", value)
        elif value == 3:
            return tag("three", value)
        else:
            return tag("other", value)

    return inner(status)


def chain_in_a_method_of_a_local_class(status):
    class Local:
        def run(self, value):
            # expect: KNR001
            if value == 1:
                return tag("one", value)
            elif value == 2:
                return tag("two", value)
            elif value == 3:
                return tag("three", value)
            else:
                return tag("other", value)

    return Local().run(status)


def explicit_super_arguments(status):
    class Base:
        def run(self, value):
            return tag("base", value)

    class Child(Base):
        def run(self, value):
            # expect: KNR001
            if value == 1:
                return super(Child, self).run(1)
            elif value == 2:
                return super(Child, self).run(2)
            elif value == 3:
                return super(Child, self).run(3)
            else:
                return super(Child, self).run(0)

    return Child().run(status)


def explicit_dir_argument(status):
    # expect: KNR001
    if status == 1:
        return tag("one", len(dir(status)))
    elif status == 2:
        return tag("two", len(dir(status)))
    elif status == 3:
        return tag("three", len(dir(status)))
    else:
        return tag("other", len(dir(status)))


def comments_outside_the_chain(status):
    # a comment above the marker
    # expect: KNR001
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def chain_in_the_else_branch_of_a_larger_chain(status):
    # ok: the body of the else is an `if` statement, not an expression or a `return`
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        # expect: KNR001
        if status == 4:
            return tag("four", status)
        elif status == 5:
            return tag("five", status)
        elif status == 6:
            return tag("six", status)
        else:
            return tag("other", status)


# Not reported: the arms.


def two_statements_in_an_arm(status):
    calls = []
    # ok: an arm with two statements
    if status == 1:
        calls.append("one")
        calls.append("uno")
    elif status == 2:
        calls.append("two")
    elif status == 3:
        calls.append("three")
    return calls


def two_statements_on_one_line(status):
    calls = []
    # ok: an arm with two statements
    if status == 1:
        calls.append("one")
    elif status == 2:
        calls.append("two")
    elif status == 3:
        calls.append("three"); calls.append("tres")
    return calls


def two_statements_in_the_else(status):
    calls = []
    # ok: an else with two statements
    if status == 1:
        calls.append("one")
    elif status == 2:
        calls.append("two")
    elif status == 3:
        calls.append("three")
    else:
        calls.append("other")
        calls.append("otro")
    return calls


def an_assignment_arm(status):
    calls = []
    # ok: an assignment is not an expression statement
    if status == 1:
        calls.append("one")
    elif status == 2:
        calls = ["two"]
    elif status == 3:
        calls.append("three")
    return calls


def an_augmented_assignment_arm(status):
    calls = []
    # ok: an assignment is not an expression statement
    if status == 1:
        calls.append("one")
    elif status == 2:
        calls += ["two"]
    elif status == 3:
        calls.append("three")
    return calls


def a_raise_arm(status):
    calls = []
    # ok: `raise` is not an expression statement
    if status == 1:
        calls.append("one")
    elif status == 2:
        raise ValueError(status)
    elif status == 3:
        calls.append("three")
    return calls


def a_pass_arm(status):
    calls = []
    # ok: `pass` is not an expression statement
    if status == 1:
        calls.append("one")
    elif status == 2:
        pass
    elif status == 3:
        calls.append("three")
    return calls


def a_del_arm(status):
    calls = ["x"]
    # ok: `del` is not an expression statement
    if status == 1:
        calls.append("one")
    elif status == 2:
        del calls[0]
    elif status == 3:
        calls.append("three")
    return calls


def a_break_arm(status):
    calls = []
    for item in ITEMS:
        # ok: `break` is not an expression statement
        if status == 1:
            calls.append(item)
        elif status == 2:
            break
        elif status == 3:
            calls.append(-item)
    return calls


def a_continue_arm(status):
    calls = []
    for item in ITEMS:
        # ok: `continue` is not an expression statement
        if status == 1:
            calls.append(item)
        elif status == 2:
            continue
        elif status == 3:
            calls.append(-item)
        calls.append("end")
    return calls


def a_nested_block_arm(status):
    calls = []
    # ok: an arm that is a `for` loop
    if status == 1:
        calls.append("one")
    elif status == 2:
        for item in ITEMS:
            calls.append(item)
    elif status == 3:
        calls.append("three")
    return calls


def a_nested_if_arm(status):
    calls = []
    # ok: an arm that is an `if` statement
    if status == 1:
        calls.append("one")
    elif status == 2:
        if calls:
            calls.append("two")
    elif status == 3:
        calls.append("three")
    return calls


def a_return_and_expression_arms_mixed(status):
    calls = []
    # ok: expression statements mixed with a `return`
    if status == 1:
        calls.append("one")
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        calls.append("three")
    else:
        calls.append("other")
    return calls


def a_return_chain_with_an_expression_else(status):
    calls = []
    # ok: `return` arms with an else that is an expression statement
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        calls.append("other")
    return calls


def a_return_chain_without_else(status):
    # ok: without an else, the chain falls through to the code after it
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    return tag("after", status)


def a_bare_return_arm(status):
    # ok: a bare `return` has no value to put in a lambda
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def returns_of_int_literals(status):
    # ok: SIM116 reports it: every arm returns a literal
    if status == 1:
        return 10
    elif status == 2:
        return 20
    elif status == 3:
        return 30
    else:
        return 0


def returns_of_str_literals(status):
    # ok: SIM116 reports it: every arm returns a literal
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    else:
        return "other"


def returns_of_bytes_and_singletons(status):
    # ok: SIM116 reports it: every arm returns a literal
    if status == 1:
        return b"one"
    elif status == 2:
        return True
    elif status == 3:
        return None
    else:
        return False


def literal_arms_with_a_name_in_the_else(status):
    # ok: SIM116 reports it: a name is a value without effects
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    else:
        return LIMIT


def literal_arms_with_an_attribute_in_the_else(status):
    # ok: SIM116 reports it: an attribute is a value without effects
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    else:
        return Color.RED


def literal_arms_with_none_in_the_else(status):
    # ok: SIM116 reports it: `None` is a literal
    if status == 1:
        return "one"
    elif status == 2:
        return "two"
    elif status == 3:
        return "three"
    else:
        return None


def names_and_attributes_only(status):
    # ok: SIM116 reports it: every arm returns a name or an attribute
    if status == 1:
        return LIMIT
    elif status == 2:
        return Color.RED
    elif status == 3:
        return ITEMS
    else:
        return mod.Color


# Not reported: bare names and arithmetic as compared values.


def a_bare_name_key(status):
    # ok: `case LIMIT:` would be a capture pattern
    if status == 1:
        return tag("one", status)
    elif status == LIMIT:
        return tag("limit", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def an_arithmetic_key(status):
    # ok: `LIMIT + 1` is not a supported condition
    if status == 1:
        return tag("one", status)
    elif status == LIMIT + 1:
        return tag("next", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_bare_name_key_in_a_loop(status):
    calls = []
    for item in ITEMS:
        # ok: `case item:` would be a capture pattern
        if status == item:
            calls.append(("same", item))
        elif status == 2:
            calls.append(("two", item))
        elif status == 3:
            calls.append(("three", item))
        else:
            calls.append(("other", item))
    return calls


def an_arithmetic_key_in_a_loop(status):
    calls = []
    for item in ITEMS:
        # ok: `item + 1` is not a supported condition
        if status == 1:
            calls.append(("one", item))
        elif status == item + 1:
            calls.append(("next", item))
        elif status == 3:
            calls.append(("three", item))
        else:
            calls.append(("other", item))
    return calls


# Not reported: bodies that behave differently inside a lambda.


def a_yield_in_a_body(status):
    calls = []
    # ok: a `yield` would make the lambda a generator
    if status == 1:
        calls.append("one")
    elif status == 2:
        yield tag("two", status)
    elif status == 3:
        calls.append("three")
    yield calls


def a_yield_from_in_a_body(status):
    calls = []
    # ok: a `yield from` would make the lambda a generator
    if status == 1:
        calls.append("one")
    elif status == 2:
        calls.append("two")
    elif status == 3:
        calls.append("three")
    else:
        yield from ITEMS
    yield calls


async def an_await_in_a_body(status):
    calls = []
    # ok: an `await` is not allowed in a lambda
    if status == 1:
        calls.append("one")
    elif status == 2:
        await tag("two", status)
    elif status == 3:
        calls.append("three")
    return calls


def a_walrus_in_a_body(status):
    # ok: a walrus binds in the lambda instead of the function
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return (found := tag("two", status))
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def zero_argument_super(status):
    class Base:
        def run(self, value):
            return tag("base", value)

    class Child(Base):
        def run(self, value):
            # ok: a zero-argument `super()` needs the `__class__` cell of the method
            if value == 1:
                return super().run(1)
            elif value == 2:
                return super().run(2)
            elif value == 3:
                return super().run(3)
            else:
                return super().run(0)

    return Child().run(status)


def zero_argument_locals(status):
    # ok: `locals()` would see the lambda, not the function
    if status == 1:
        return tag("one", locals())
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def zero_argument_vars(status):
    # ok: `vars()` would see the lambda, not the function
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", vars())
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def zero_argument_dir(status):
    # ok: `dir()` would see the lambda, not the function
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", dir())


def an_eval_in_a_body(status):
    # ok: `eval` runs in the scope of the lambda
    if status == 1:
        return tag("one", eval("status"))
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def an_exec_in_a_body(status):
    calls = []
    # ok: `exec` runs in the scope of the lambda
    if status == 1:
        calls.append("one")
    elif status == 2:
        exec("calls.append('two')")
    elif status == 3:
        calls.append("three")
    return calls


# Not reported: a chain whose nearest scope is a class body.


def a_chain_in_a_class_body(status):
    calls = []

    class Local:
        # ok: a lambda in a class body cannot see the names of the class
        if status == 1:
            calls.append("one")
        elif status == 2:
            calls.append("two")
        elif status == 3:
            calls.append("three")

    return calls


def a_chain_in_an_if_in_a_class_body(status):
    calls = []

    class Local:
        if calls == []:
            # ok: the nearest scope is the class body
            if status == 1:
                calls.append("one")
            elif status == 2:
                calls.append("two")
            elif status == 3:
                calls.append("three")

    return calls


def a_chain_in_a_for_in_a_class_body(status):
    calls = []

    class Local:
        for item in ITEMS:
            # ok: the nearest scope is the class body
            if status == 1:
                calls.append(("one", item))
            elif status == Color.GREEN:
                calls.append(("two", item))
            elif status == 3:
                calls.append(("three", item))

    return calls


def a_chain_in_a_try_in_a_class_body(status):
    calls = []

    class Local:
        try:
            # ok: the nearest scope is the class body
            if status == 1:
                calls.append("one")
            elif status == 2:
                calls.append("two")
            elif status == 3:
                calls.append("three")
        finally:
            pass

    return calls


# Not reported: arms that compare with `is`, which a dict key lookup cannot do.


def an_is_none_arm(status):
    # ok: an `is None` arm
    if status == 1:
        return tag("one", status)
    elif status is None:
        return tag("none", status)
    elif status == 2:
        return tag("two", status)
    else:
        return tag("other", status)


def an_is_true_arm(status):
    # ok: an `is True` arm
    if status == 1:
        return tag("one", status)
    elif status is True:
        return tag("true", status)
    elif status == 2:
        return tag("two", status)
    else:
        return tag("other", status)


def an_is_false_arm(status):
    # ok: an `is False` arm
    if status == 1:
        return tag("one", status)
    elif status is False:
        return tag("false", status)
    elif status == 2:
        return tag("two", status)
    else:
        return tag("other", status)


# Not reported: keys that are equal as dict keys, or that cannot be compared as keys.


def one_and_one_point_zero(status):
    # ok: `1` and `1.0` are the same dict key
    if status == 1:
        return tag("int", status)
    elif status == 1.0:
        return tag("float", status)
    elif status == 2:
        return tag("two", status)
    else:
        return tag("other", status)


def zero_and_zero_point_zero(status):
    # ok: `0` and `0.0` are the same dict key
    if status == 0:
        return tag("int", status)
    elif status == 0.0:
        return tag("float", status)
    elif status == 2:
        return tag("two", status)
    else:
        return tag("other", status)


def zero_and_negative_zero(status):
    # ok: `0` and `-0.0` are the same dict key
    if status == 0:
        return tag("int", status)
    elif status == -0.0:
        return tag("float", status)
    elif status == 2:
        return tag("two", status)
    else:
        return tag("other", status)


def equal_keys_in_one_arm(status):
    # ok: `1` and `1.0` are the same dict key
    if status in (1, 1.0):
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def equal_keys_with_other_spellings(status):
    # ok: `10` and `1e1` are the same dict key
    if status == 10:
        return tag("ten", status)
    elif status == 1e1:
        return tag("float ten", status)
    elif status == 2:
        return tag("two", status)
    else:
        return tag("other", status)


def an_infinite_float_key(status):
    # ok: a float key that is infinite
    if status == 1e999:
        return tag("infinite", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_complex_key(status):
    # ok: a complex key
    if status == 1j:
        return tag("i", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


# Not reported: a comment anywhere in the chain would be lost.


def a_comment_after_the_first_colon(status):
    # ok: a comment after the header of the first arm
    if status == 1:  # one
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_comment_between_arms(status):
    # ok: a comment on a line of its own before an `elif`
    if status == 1:
        return tag("one", status)
    # the second arm
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_comment_in_a_body(status):
    # ok: a comment in the body of an arm
    if status == 1:
        return tag("one", status)
    elif status == 2:
        # two
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_comment_after_a_body_statement(status):
    # ok: a comment at the end of the line of a body statement
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)  # two
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_comment_after_the_else(status):
    # ok: a comment after the `else`
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:  # anything else
        return tag("other", status)


def a_comment_in_the_else_body(status):
    # ok: a comment in the body of the else
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        # anything else
        return tag("other", status)


def a_comment_in_a_condition(status):
    # ok: a comment inside a condition
    if status == 1 or (
        status == 4  # four
    ):
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


# Not reported: the reasons KNR001 reports a chain without a fix on 3.10 and later.


def a_duplicate_value(status):
    # ok: `1` is compared twice
    if status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 1:
        return tag("uno", status)
    else:
        return tag("other", status)


def equals_none(status):
    # ok: `== None` compares with `==`, which a dict key lookup cannot tell from `is`
    if status == None:
        return tag("none", status)
    elif status == 1:
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    else:
        return tag("other", status)


def none_in_a_membership_test(status):
    # ok: `None` inside an `in` collection
    if status in (1, None):
        return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def membership_in_a_set(status):
    # ok: `in {...}` hashes the subject
    if status in {1, 2}:
        return tag("low", status)
    elif status == 3:
        return tag("three", status)
    elif status == 4:
        return tag("four", status)
    else:
        return tag("other", status)


def a_flipped_float_comparison(status):
    # ok: a float on the left may answer for a subclass of the subject
    if 1.5 == status:
        return tag("one and a half", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_flipped_dotted_name(status):
    # ok: a name on the left may answer for a subclass of the subject
    if Color.RED == status:
        return tag("red", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_multi_line_string_in_a_body(status):
    # ok: re-indenting a body would change the string
    if status == 1:
        return tag("""one
        uno""", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_line_continuation_in_a_body(status):
    # ok: a backslash continuation in a body
    if status == 1:
        return tag("one", \
            status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)


def a_body_on_the_header_line(status):
    # ok: the first statement of an arm is on the line of its header
    if status == 1: return tag("one", status)
    elif status == 2:
        return tag("two", status)
    elif status == 3:
        return tag("three", status)
    else:
        return tag("other", status)
