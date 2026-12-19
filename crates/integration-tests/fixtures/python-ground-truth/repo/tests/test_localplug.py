"""tests/test_localplug.py module."""


def test_entry_point_fixture(localplug_value):
    assert localplug_value == 7
