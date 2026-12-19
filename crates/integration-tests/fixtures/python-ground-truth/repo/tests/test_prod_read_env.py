"""tests/test_prod_read_env.py module."""

from prodenv.reader import load_limits


def test_limits():
    assert load_limits()["max"] == 5
