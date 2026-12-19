"""src/typed/service.py module."""

from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from typed.types_only import Thing


def describe(item: Thing | None = None) -> str:
    return "none" if item is None else "thing"
