"""tests/test_plugins_a.py module."""

pytest_plugins = ["tests_support.extra"]


def test_declares_the_plugin(extra_value):
    assert extra_value == "extra"
