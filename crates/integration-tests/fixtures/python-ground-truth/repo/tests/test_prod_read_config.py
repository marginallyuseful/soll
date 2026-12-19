"""tests/test_prod_read_config.py module."""

from prodread.reader import load_config


def test_config():
    assert load_config()["retries"] == 3
