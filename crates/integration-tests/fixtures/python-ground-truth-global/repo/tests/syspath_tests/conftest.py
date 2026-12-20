"""tests/syspath_tests/conftest.py module."""

import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, os.environ.get("GT_EXTRA", str(ROOT / "extra")))
