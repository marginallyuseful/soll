"""tests/test_runpy_computed.py module."""

import os
import runpy
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / (os.environ.get("GT_SCRIPT", "calc") + ".py")


def test_runpy_computed_path():
    assert runpy.run_path(str(SCRIPT))["RESULT"] == 6
