"""tests/test_plugins_b.py module."""

def test_uses_plugin_declared_by_another_file(extra_value):
    assert extra_value == "extra"
