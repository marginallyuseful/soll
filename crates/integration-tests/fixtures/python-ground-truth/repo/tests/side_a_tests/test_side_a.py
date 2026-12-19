"""tests/side_a_tests/test_side_a.py module."""

import sys


def test_side_directory_is_on_the_path():
    assert any(entry.endswith("sidefx") for entry in sys.path)
