"""tests_support/early2.py module."""


def pytest_configure(config):
    config.addinivalue_line("markers", "early2: marker from the argfile plugin")
