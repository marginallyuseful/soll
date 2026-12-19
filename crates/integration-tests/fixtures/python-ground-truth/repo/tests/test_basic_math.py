"""tests/test_basic_math.py module."""

from basic.math_ops import add


def test_add():
    assert add(2, 3) == 5


def test_add_negative():
    assert add(-1, 1) == 0
