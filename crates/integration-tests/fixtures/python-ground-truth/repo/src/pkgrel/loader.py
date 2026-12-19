"""src/pkgrel/loader.py module."""

from importlib import import_module


def load_name():
    return import_module(".c", package=__package__).NAME
