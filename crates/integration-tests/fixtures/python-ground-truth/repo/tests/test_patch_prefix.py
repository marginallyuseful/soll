"""tests/test_patch_prefix.py module."""

from unittest import mock


def test_patch_target_where_a_submodule_has_the_name_of_a_class():
    with mock.patch("prefixpkg.Worker.run", return_value=2) as fake:
        assert fake() == 2
