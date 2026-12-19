"""src/envimp/loader.py module."""

import importlib
import os


def backend():
    return importlib.import_module(os.environ.get("GT_BACKEND", "envimp.backend"))
