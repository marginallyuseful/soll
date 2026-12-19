"""src/relimp/loader.py module."""

from importlib import import_module


def load_name():
    return import_module(".target", package="relimp.sub").NAME
