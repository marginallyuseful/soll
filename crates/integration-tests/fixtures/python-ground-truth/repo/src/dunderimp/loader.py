"""src/dunderimp/loader.py module."""


def load_name():
    return __import__("dunderimp.target", fromlist=["NAME"]).NAME
