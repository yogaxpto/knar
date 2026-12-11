"""Two-arm cases for KNR002 (isinstance-chain-to-match), linted with `min-branches = 2`.

The differential harness writes a `knar.toml` holding `[rules.isinstance-chain-to-match]` and
`min-branches = 2` above the copy it lints. The line directly above the `if` of a chain says what
knar does with it then: `# expect: KNR002` means the chain is reported with a safe `match` fix,
`# ok: <reason>` means it is not reported. Every chain marked `expect` has exactly two arms (the
`if`, then one `elif` or an `else`), so with the default `min-branches` of 3 none is reported.
Every case is a top-level function or a method of a top-level class; its arms return distinct
values or make distinct calls.
"""

CALLS = []


class Animal:
    pass


class Dog(Animal):
    pass


# Reported: an `if` and an `elif`.


def if_and_elif_one_class_per_arm(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif isinstance(value, str):
        return "str"


def if_and_elif_tuples(value):
    # expect: KNR002
    if isinstance(value, (int, float)):
        return "number"
    elif isinstance(value, (str, bytes)):
        return "text"


def if_and_elif_side_effects(value):
    # expect: KNR002
    if isinstance(value, dict):
        CALLS.append("dict")
    elif isinstance(value, set):
        CALLS.append("set")
    return "done"


def if_and_elif_module_classes(value):
    # expect: KNR002
    if isinstance(value, Dog):
        return "dog"
    elif isinstance(value, Animal):
        return "animal"


def if_and_elif_bool_before_int(value):
    # expect: KNR002
    if isinstance(value, bool):
        return "bool"
    elif isinstance(value, int):
        return "int"


# Reported: an `if` and an `else`.


def if_and_else_one_class(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    else:
        return "other"


def if_and_else_tuple(value):
    # expect: KNR002
    if isinstance(value, (list, tuple)):
        return "sequence"
    else:
        return "other"


def if_and_else_side_effects(value):
    # expect: KNR002
    if isinstance(value, bytes):
        CALLS.append("bytes")
    else:
        CALLS.append("other")


def if_and_else_or_of_isinstance_calls(value):
    # expect: KNR002
    if isinstance(value, int) or isinstance(value, float):
        return "number"
    else:
        return "other"


def if_and_else_attribute_subject(event):
    # expect: KNR002
    if isinstance(event.payload, str):
        return "text"
    else:
        return "other"


def if_and_else_in_a_loop(items):
    results = []
    for item in items:
        # expect: KNR002
        if isinstance(item, int):
            results.append("int")
        else:
            results.append("other")
    return results


class Describer:
    def describe(self, value):
        # expect: KNR002
        if isinstance(value, str):
            return "str"
        else:
            return "other"


# Reported, safe fix: partial chains of two arms. The first arm fits and the second does not:
# one `case` besides `case _:`, which holds the second arm as an `if`.


def partial_two_arms_whose_subject_changes(left, right):
    # expect: KNR002
    if isinstance(left, int):
        return "left"
    elif isinstance(right, str):
        return "right"


def partial_two_arms_mixing_isinstance_and_comparison(value):
    # expect: KNR002
    if isinstance(value, int):
        return "int"
    elif value == "a":
        return "a"


# Not reported.


def single_if(value):
    # ok: one arm
    if isinstance(value, int):
        return "int"


def two_arms_with_a_union(value):
    # ok: `int | str` is not a class pattern
    if isinstance(value, int | str):
        return "int or str"
    else:
        return "other"
