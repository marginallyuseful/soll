"""tests_support/extra.py module."""

import pytest


@pytest.fixture
def extra_value():
    return "extra"


@pytest.fixture(autouse=True)
def extra_session_guard():
    return None
