"""tests/hook_tests/conftest.py module."""

import pytest


def pytest_collection_modifyitems(config, items):
    for item in items:
        item.add_marker(pytest.mark.skipif(False, reason="never skipped"))
