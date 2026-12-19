"""src/aliaspkg/installer.py module."""

import importlib
import sys

sys.modules["aliaspkg.alias"] = importlib.import_module("aliaspkg.real_impl")
