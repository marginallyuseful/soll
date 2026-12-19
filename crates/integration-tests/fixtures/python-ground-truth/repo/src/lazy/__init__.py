"""src/lazy/__init__.py module."""

from importlib import import_module

_MAP = {"Fast": "_fast"}


def __getattr__(name):
    if name not in _MAP:
        raise AttributeError(name)
    return getattr(import_module(f"lazy.{_MAP[name]}"), name)
