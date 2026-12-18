"""tests/test_chain_b.py module."""

from chain.sub.other import other


def test_chain_other():
    assert other() == "chain-other"
