"""tests/test_params_computed.py module."""

import os

from params.loader import load
from tests_support.targets import DEFAULT_TARGET


def test_computed_name():
    name = os.environ.get("PARAMS_TARGET_NAME", DEFAULT_TARGET)
    assert load(name).value() == "b"
