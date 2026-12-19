"""tests_support/early.py module."""

import pytest


def pytest_configure(config):
    config.addinivalue_line("markers", "early: marker registered by the early plugin")


@pytest.fixture
def early_value():
    return "early"
