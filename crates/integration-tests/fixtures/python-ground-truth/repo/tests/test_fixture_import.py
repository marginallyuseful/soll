"""tests/test_fixture_import.py module."""

from tests_support.fx import db


def test_imported_fixture(db):
    assert db == "db"
