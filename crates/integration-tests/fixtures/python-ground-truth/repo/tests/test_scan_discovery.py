"""tests/test_scan_discovery.py module."""

from scanpkg.discovery import discover


def test_scan_finds_the_plugins():
    assert discover() == ["a", "b"]
