"""tests/test_params_path_literal.py module."""

import json

from params.reader import read_config


def test_literal_path():
    assert json.loads(read_config("data/settings.json"))["name"] == "settings"
