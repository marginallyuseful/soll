"""tests/test_spec_computed.py module."""

import importlib.util
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MODULE_PATH = ROOT / "loadable" / (os.environ.get("GT_LOADABLE", "shout") + ".py")


def test_spec_computed_path():
    spec = importlib.util.spec_from_file_location("shout", MODULE_PATH)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    assert module.shout("x") == "X"
