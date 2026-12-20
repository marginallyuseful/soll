"""tests/test_optional_import.py module."""

from opt.use import dumps


def test_optional_import_with_fallback():
    assert dumps(3) == "3"
