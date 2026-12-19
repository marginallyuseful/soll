"""src/params/loader.py module."""

import importlib


def load(name):
    return importlib.import_module(name)
