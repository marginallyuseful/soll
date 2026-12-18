"""tests_support/paths.py module."""

from pathlib import Path


def data(name):
    return Path(__file__).parent / name
