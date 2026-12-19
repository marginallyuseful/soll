"""tests/test_chain_a.py module."""

from chain.sub.mod import chain_value


def test_chain_mod():
    assert chain_value() == "chain-mod"
