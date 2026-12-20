"""typed_status/tests/test_status.py module."""

from types import SimpleNamespace
from typing import Any

from status_app.service import describe


def make_item() -> Any:
    return SimpleNamespace(name="item")


def test_describe():
    assert describe(make_item()) == "item"
