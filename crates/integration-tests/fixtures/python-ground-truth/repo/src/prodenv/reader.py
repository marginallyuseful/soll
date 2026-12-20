"""src/prodenv/reader.py module."""

import json
import os
from pathlib import Path

from prodenv.settings import SETTINGS


def load_limits():
    base = Path(os.environ.get("PRODENV_DATA_DIR", SETTINGS.data_dir))
    return json.loads((base / "limits.json").read_text())
