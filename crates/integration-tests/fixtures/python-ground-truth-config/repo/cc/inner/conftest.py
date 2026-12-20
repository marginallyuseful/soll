"""cc/inner/conftest.py module."""

import pytest


@pytest.fixture
def inner_value():
    return "inner"
