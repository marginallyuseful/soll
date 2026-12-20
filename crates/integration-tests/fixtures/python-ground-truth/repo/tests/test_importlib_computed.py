"""tests/test_importlib_computed.py module."""

from dyn.registry import load_all


def test_computed_import_module():
    assert load_all() == ["one", "two"]
