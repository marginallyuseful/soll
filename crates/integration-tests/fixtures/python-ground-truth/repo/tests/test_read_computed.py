"""tests/test_read_computed.py module."""

import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DATA_DIR = Path(os.environ.get("GT_DATA_DIR", str(ROOT / "data")))


def test_read_unresolved_path():
    assert json.loads((DATA_DIR / "unresolved.json").read_text()) == {"limit": 9}
