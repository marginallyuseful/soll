"""tests/test_patch_string.py module."""

from unittest import mock


def test_patch_context_manager():
    with mock.patch("patchpkg.mod.fetch", return_value=5) as fake:
        assert fake() == 5


@mock.patch("patchpkg.mod.fetch", return_value=6)
def test_patch_decorator(fake):
    assert fake() == 6
