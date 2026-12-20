"""tests/anc_tests/anc_inner/test_anc_top.py module."""

from anc_top import top_value


def test_top_value():
    assert top_value() == "top"
