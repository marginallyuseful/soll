"""tests/test_warns.py module."""

from warnpkg.legacy import old


def test_deprecated_call_returns_one():
    assert old() == 1
