"""tests/test_alias_a_installs.py module."""

import aliaspkg.installer  # noqa: F401
import aliaspkg.alias as alias


def test_alias_after_install():
    assert alias.answer() == 42
