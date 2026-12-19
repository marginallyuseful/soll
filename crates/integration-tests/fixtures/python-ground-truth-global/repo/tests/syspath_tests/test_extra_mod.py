"""tests/syspath_tests/test_extra_mod.py module."""

from extra_mod import answer


def test_answer():
    assert answer() == 42
