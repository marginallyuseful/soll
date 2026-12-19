"""tests/test_importorskip.py module."""

import pytest

ops = pytest.importorskip("skippkg.ops")


def test_double():
    assert ops.double(2) == 4
