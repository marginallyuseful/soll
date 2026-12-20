"""tests/test_data_file.py module."""

import json
from pathlib import Path


def test_reads_data_next_to_test():
    path = Path(__file__).parent / "data" / "x.json"
    assert json.loads(path.read_text())["value"] == 42
