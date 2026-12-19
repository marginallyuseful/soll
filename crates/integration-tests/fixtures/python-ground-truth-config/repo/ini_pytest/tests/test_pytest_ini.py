"""ini_pytest/tests/test_pytest_ini.py module."""

from ini_pytest_mod import value


def test_value():
    assert value() == "ini_pytest"
