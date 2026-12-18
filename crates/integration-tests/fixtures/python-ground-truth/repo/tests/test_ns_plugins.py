"""tests/test_ns_plugins.py module."""

from nsp.beta import where


def test_namespace_plugins_portion():
    assert where() == "plugins_root"
