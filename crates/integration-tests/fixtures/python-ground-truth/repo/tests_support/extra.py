"""tests_support/extra.py module."""

import pytest


@pytest.fixture
def extra_value():
    return "extra"
