"""tests/test_prod_read_rates.py module."""

from prodread.reader import load_rates


def test_rates():
    assert load_rates()["usd"] == 1.0
