"""tests/test_subprocess_computed.py module."""

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / (os.environ.get("GT_REPORT", "report") + ".py")


def test_subprocess_computed_path():
    result = subprocess.run([sys.executable, str(SCRIPT)], capture_output=True, text=True)
    assert result.returncode == 0
    assert result.stdout.strip() == "report ok"
