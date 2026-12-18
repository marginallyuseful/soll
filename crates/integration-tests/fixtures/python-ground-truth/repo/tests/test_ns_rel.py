"""tests/test_ns_rel.py module."""

from nsrel.pkg.mod import value


def test_relative_import_above_namespace_package():
    assert value() == 1
