"""tests/test_script_subprocess.py module."""

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def test_script_runs():
    result = subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "tool.py")],
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0
    assert json.loads(result.stdout) == {"sum": 10}
