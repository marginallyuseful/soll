"""tests/test_patch_class.py module."""

from unittest import mock


def test_patch_a_method_of_a_class():
    with mock.patch("patchpkg.client.Client.fetch", return_value=7) as fake:
        assert fake() == 7
