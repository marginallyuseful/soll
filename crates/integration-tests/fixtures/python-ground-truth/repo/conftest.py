"""conftest.py module."""

import pytest

pytest_plugins = ["tests_support.plugin"]


@pytest.fixture
def root_value():
    return "root"
