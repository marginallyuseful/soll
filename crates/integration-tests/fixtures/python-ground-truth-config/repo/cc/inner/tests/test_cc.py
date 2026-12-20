"""cc/inner/tests/test_cc.py module."""


def test_inner_fixture(inner_value):
    assert inner_value == "inner"
