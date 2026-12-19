"""src/prodread/reader.py module."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def load_config():
    return json.loads((ROOT / "data" / "config.json").read_text())


def load_rates():
    return json.loads((ROOT / "data" / "rates.json").read_text())
