"""tests/test_spec_load.py module."""

import importlib.util
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def load_greeter():
    spec = importlib.util.spec_from_file_location("greeter", ROOT / "loadable" / "greeter.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_module_loaded_by_file_path():
    assert load_greeter().greet("x") == "hello x"
