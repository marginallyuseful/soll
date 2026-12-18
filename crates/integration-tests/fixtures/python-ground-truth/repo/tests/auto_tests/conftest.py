"""tests/auto_tests/conftest.py module."""

import pytest


@pytest.fixture(autouse=True)
def auto_flag(monkeypatch):
    monkeypatch.setenv("AUTO_FLAG", "on")
