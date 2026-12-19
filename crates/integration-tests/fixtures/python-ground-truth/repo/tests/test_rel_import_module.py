"""tests/test_rel_import_module.py module."""

from relimp.loader import load_name


def test_relative_import_module_with_package():
    assert load_name() == "target"
