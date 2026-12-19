"""tests/auto_tests/test_autouse_b.py module."""

import os


def test_autouse_applies_to_every_test_in_dir():
    assert os.environ["AUTO_FLAG"] == "on"
