"""tests/hooks_only/conftest.py module."""

import pytest


def pytest_collection_modifyitems(config, items):
    for item in items:
        item.user_properties.append(("hooks_only", pytest.__name__))
