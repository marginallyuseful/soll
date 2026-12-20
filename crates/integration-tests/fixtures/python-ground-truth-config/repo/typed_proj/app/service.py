"""typed_proj/app/service.py module."""

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from mypy_only.types import Thing


def describe(item: "Thing") -> str:
    return item.name
