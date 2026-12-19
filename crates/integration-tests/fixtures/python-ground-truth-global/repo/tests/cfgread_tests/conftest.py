"""tests/cfgread_tests/conftest.py module."""

import json
import os
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]


@pytest.fixture
def cfg():
    return json.loads((Path(os.environ.get("GT_CFG_DIR", str(ROOT / "data"))) / "c.json").read_text())
