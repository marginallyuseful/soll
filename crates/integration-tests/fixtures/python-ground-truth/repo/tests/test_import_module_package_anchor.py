"""tests/test_import_module_package_anchor.py module."""

from pkgrel.loader import load_name


def test_import_module_with_package_anchor():
    assert load_name() == "c"
