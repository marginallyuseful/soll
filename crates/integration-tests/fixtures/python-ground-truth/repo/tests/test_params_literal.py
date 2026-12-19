"""tests/test_params_literal.py module."""

from params.loader import load


def test_literal_name():
    assert load("params.target_a").value() == "a"
