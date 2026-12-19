"""tests/test_conftest_root.py module."""

def test_root_fixture(root_value):
    assert root_value == "root"
