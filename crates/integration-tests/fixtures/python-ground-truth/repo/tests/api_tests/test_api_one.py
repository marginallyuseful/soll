"""tests/api_tests/test_api_one.py module."""

from . import VERSION


def test_version_from_package_init():
    assert VERSION == "1"
