"""tests/test_rel_sibling.py module."""

from rel.sibling import sib


def test_sibling_relative_import():
    assert sib() == 20
