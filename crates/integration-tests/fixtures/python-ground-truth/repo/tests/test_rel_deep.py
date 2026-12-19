"""tests/test_rel_deep.py module."""

from rel.inner.deep import deep


def test_parent_relative_import():
    assert deep() == 20
