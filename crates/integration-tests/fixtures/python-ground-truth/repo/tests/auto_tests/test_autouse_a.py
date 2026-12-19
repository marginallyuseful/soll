"""tests/auto_tests/test_autouse_a.py module."""

import os


def test_autouse_sets_env():
    assert os.environ.get("AUTO_FLAG") == "on"
