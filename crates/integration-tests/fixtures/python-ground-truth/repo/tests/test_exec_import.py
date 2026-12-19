"""tests/test_exec_import.py module."""

from hiddenpkg.runner import build_value


def test_exec_value():
    assert build_value() == "hidden"
