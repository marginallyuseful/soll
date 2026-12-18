"""tests/test_param_helper.py module."""

import json

import pytest

from tests_support.paths import data

ROWS = json.loads(data("rows.json").read_text())


@pytest.mark.parametrize("n", ROWS)
def test_row(n):
    assert n >= 10
