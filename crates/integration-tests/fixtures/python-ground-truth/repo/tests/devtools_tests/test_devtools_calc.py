"""tests/devtools_tests/test_devtools_calc.py module."""

from calc import triple


def test_sys_path_insert_from_conftest():
    assert triple(2) == 6
