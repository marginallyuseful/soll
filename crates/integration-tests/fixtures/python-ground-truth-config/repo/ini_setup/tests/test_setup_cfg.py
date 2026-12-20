"""ini_setup/tests/test_setup_cfg.py module."""

from ini_setup_mod import value


def test_value():
    assert value() == "ini_setup"
