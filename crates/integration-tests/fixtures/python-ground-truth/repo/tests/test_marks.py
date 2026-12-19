"""tests/test_marks.py module."""

import pytest


@pytest.mark.custom_unregistered
def test_unregistered_mark():
    assert 2 > 1
