"""tests/chain_tests/test_conftest_override.py module."""

def test_nested_override(root_value):
    assert root_value == "root+nested"
