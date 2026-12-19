"""tests/pkg_tests/test_in_pkg.py module."""

from . import SHARED


def test_depends_on_package_init():
    assert SHARED == "shared"
