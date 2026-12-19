"""tests/test_param_file.py module."""

import json
from pathlib import Path

import pytest

CASES = json.loads((Path(__file__).parent / "data" / "cases.json").read_text())


@pytest.mark.parametrize("n", CASES)
def test_case(n):
    assert n > 0
