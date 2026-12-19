"""tests/cfgread_tests/test_cfg_a.py module."""


def test_mode(cfg):
    assert cfg["mode"] == "fast"
