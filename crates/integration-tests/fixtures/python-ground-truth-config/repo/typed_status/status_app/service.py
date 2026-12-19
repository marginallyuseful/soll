"""typed_status/status_app/service.py module."""

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from status_only.shapes import Thing


def describe(item: "Thing") -> str:
    return item.name
