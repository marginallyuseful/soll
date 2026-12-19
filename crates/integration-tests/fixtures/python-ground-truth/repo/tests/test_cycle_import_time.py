"""tests/test_cycle_import_time.py module."""

from cyc.c import fc


def test_import_time_cycle_still_loads():
    assert fc() == "leaf-c"
