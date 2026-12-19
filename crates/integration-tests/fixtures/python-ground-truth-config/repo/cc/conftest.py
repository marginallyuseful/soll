"""cc/conftest.py module."""

import pytest


@pytest.fixture
def outer_value():
    return "outer"
