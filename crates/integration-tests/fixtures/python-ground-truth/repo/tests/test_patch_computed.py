"""tests/test_patch_computed.py module."""

import os
from unittest import mock

TARGET = os.environ.get("GT_PATCH_TARGET", "comppkg.mod") + ".fetch"


def test_patch_computed_target():
    with mock.patch(TARGET, return_value=5) as fake:
        assert fake() == 5
