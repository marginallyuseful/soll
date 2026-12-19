"""tests/test_env_import.py module."""

from envimp.loader import backend


def test_backend_from_environment():
    assert backend().name() == "default"
