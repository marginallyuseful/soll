"""tests/test_cycle.py module."""

from cyc.a import fa


def test_function_level_import_cycle():
    assert fa() == "leaf"
