"""tests/test_alias_b_only.py module."""

import aliaspkg.alias as alias


def test_alias_without_installer():
    assert alias.answer() == 42
