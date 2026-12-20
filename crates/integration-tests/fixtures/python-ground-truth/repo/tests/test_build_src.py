"""tests/test_build_src.py module."""

from bsrc_pkg.core import build_value


def test_build_value():
    assert build_value() == "built"
