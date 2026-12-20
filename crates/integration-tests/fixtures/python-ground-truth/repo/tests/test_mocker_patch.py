"""tests/test_mocker_patch.py module."""


def test_mocker_patch(mocker):
    fake = mocker.patch("mockpkg.mod.fetch", return_value="fake")
    assert fake() == "fake"
