"""nested/tests/chk_nested.py module."""

from nested_mod import value


def test_value():
    assert value() == "nested"
