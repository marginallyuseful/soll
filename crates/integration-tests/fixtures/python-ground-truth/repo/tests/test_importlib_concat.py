"""tests/test_importlib_concat.py module."""

from concat.registry import load_all


def test_concat_import_module():
    assert load_all() == ["one", "two"]
