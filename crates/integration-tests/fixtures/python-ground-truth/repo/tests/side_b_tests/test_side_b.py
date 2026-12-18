"""tests/side_b_tests/test_side_b.py module."""

from side_mod import side_value


def test_side_value_from_another_directory():
    assert side_value() == "side"
