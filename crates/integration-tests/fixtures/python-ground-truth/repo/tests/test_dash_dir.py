"""tests/test_dash_dir.py module."""

import importlib


def test_import_module_of_a_dash_directory():
    assert importlib.import_module("my-tools.helper").NAME == "helper"
