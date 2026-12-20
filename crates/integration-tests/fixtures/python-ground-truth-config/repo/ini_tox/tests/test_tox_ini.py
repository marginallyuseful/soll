"""ini_tox/tests/test_tox_ini.py module."""

from ini_tox_mod import value


def test_value():
    assert value() == "ini_tox"
