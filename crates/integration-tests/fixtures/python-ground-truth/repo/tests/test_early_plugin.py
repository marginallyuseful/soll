"""tests/test_early_plugin.py module."""

def test_early_fixture(early_value):
    assert early_value == "early"


def test_early_hook(pytestconfig):
    assert any(line.startswith("early:") for line in pytestconfig.getini("markers"))
