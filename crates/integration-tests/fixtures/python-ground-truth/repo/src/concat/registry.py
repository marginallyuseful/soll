"""src/concat/registry.py module."""

import importlib

PLUGIN_NAMES = ["p_one", "p_two"]


def load_all():
    return [importlib.import_module("concat.plugins." + name).NAME for name in PLUGIN_NAMES]
