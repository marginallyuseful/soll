"""src/dyn/loader.py module."""

import importlib


def load_literal():
    return importlib.import_module("dyn.literal_target").literal()
