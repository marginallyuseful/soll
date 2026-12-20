"""tests/test_oversized.py module."""

from oversized.big import PADDING, big_value


def test_big_value():
    assert big_value() == 42


def test_module_is_oversized():
    assert len(PADDING) > 2 * 1024 * 1024
