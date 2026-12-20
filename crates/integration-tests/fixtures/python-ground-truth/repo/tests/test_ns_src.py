"""tests/test_ns_src.py module."""

from nsp.alpha import where


def test_namespace_src_portion():
    assert where() == "src"
