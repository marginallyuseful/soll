"""src/scanpkg/discovery.py module."""

import pkgutil
from importlib import import_module

from scanpkg import plugins


def discover():
    names = [info.name for info in pkgutil.iter_modules(plugins.__path__)]
    return sorted(import_module(f"scanpkg.plugins.{name}").NAME for name in names)
