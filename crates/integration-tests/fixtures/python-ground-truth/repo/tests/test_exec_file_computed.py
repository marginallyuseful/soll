"""tests/test_exec_file_computed.py module."""

import os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BODY = ROOT / "scripts" / (os.environ.get("GT_EXEC_BODY", "exec_body") + ".py")


def test_exec_computed_path():
    namespace = {}
    exec(compile(BODY.read_text(), str(BODY), "exec"), namespace)
    assert namespace["VALUE"] == 42
