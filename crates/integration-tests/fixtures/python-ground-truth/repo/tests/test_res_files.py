"""tests/test_res_files.py module."""

from resread.res import load_rates


def test_rates_from_importlib_resources():
    assert load_rates()["usd"] == 1.0
