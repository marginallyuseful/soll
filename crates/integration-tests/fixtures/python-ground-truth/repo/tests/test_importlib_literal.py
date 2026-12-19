"""tests/test_importlib_literal.py module."""

from dyn.loader import load_literal


def test_literal_import_module():
    assert load_literal() == "literal"
