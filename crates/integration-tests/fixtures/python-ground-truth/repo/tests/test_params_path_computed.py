"""tests/test_params_path_computed.py module."""

import json

from params.reader import read_config


def test_computed_path():
    stem = "extra"
    assert json.loads(read_config("data/" + stem + ".json"))["name"] == "extra"
