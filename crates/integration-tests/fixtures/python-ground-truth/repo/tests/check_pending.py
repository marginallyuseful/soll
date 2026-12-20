"""tests/check_pending.py module."""

from basic.math_ops import add


def test_pending_behaviour():
    assert add("1", 1) == 2
