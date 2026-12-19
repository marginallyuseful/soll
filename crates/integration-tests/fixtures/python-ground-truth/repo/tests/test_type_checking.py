"""tests/test_type_checking.py module."""

from typed.service import describe


def test_type_only_import_is_not_needed():
    assert describe() == "none"
