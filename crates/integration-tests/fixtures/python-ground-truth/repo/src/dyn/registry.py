"""src/dyn/registry.py module."""

import importlib

PLUGIN_NAMES = ["p_one", "p_two"]


def load_all():
    return [importlib.import_module(f"dyn.plugins.{n}").NAME for n in PLUGIN_NAMES]
