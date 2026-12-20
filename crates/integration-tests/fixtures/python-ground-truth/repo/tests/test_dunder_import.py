"""tests/test_dunder_import.py module."""

from dunderimp.loader import load_name


def test_dunder_import_literal():
    assert load_name() == "target"
