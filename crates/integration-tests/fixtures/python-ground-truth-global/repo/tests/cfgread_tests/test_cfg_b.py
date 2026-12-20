"""tests/cfgread_tests/test_cfg_b.py module."""


def test_keys(cfg):
    assert sorted(cfg) == ["mode"]
