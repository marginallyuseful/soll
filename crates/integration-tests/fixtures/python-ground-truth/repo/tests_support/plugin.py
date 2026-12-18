"""tests_support/plugin.py module."""

import pytest


@pytest.fixture
def plugin_value():
    return "plugin"
