"""tests_support/fx.py module."""

import pytest


@pytest.fixture
def db():
    return "db"
