"""tests/chain_tests/conftest.py module."""

import pytest


@pytest.fixture
def root_value(root_value):
    return root_value + "+nested"


@pytest.fixture
def nested_only():
    return "nested-only"
