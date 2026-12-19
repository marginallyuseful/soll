"""tests/test_lazy.py module."""

from lazy import Fast


def test_lazy_attribute():
    assert Fast().speed() == "fast"
