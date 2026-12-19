"""tests/test_dup_package.py module."""

from dup.mod import ORIGIN


def test_origin():
    assert ORIGIN == "src"
