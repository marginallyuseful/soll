"""tests/test_res_pkgutil.py module."""

from resread.res import load_limits


def test_limits_from_pkgutil():
    assert load_limits()["max"] == 9
