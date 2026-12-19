"""tests/test_monkeypatch_string.py module."""

import sys


def test_monkeypatch_string_target(monkeypatch):
    monkeypatch.setattr("cfgpkg.mod.CONST", 7)
    assert sys.modules["cfgpkg.mod"].CONST == 7
