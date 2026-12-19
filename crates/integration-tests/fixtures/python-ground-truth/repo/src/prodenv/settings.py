"""src/prodenv/settings.py module."""

from pathlib import Path


class Settings:
    data_dir = Path(__file__).resolve().parents[2] / "data"


SETTINGS = Settings()
