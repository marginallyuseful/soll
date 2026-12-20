"""setuppy_plug/setup.py module."""

from setuptools import setup

setup(
    name="setuppy-plug",
    version="0.1.0",
    packages=["setuppy_plug_mod"],
    entry_points={"pytest11": ["setuppy_plug = setuppy_plug_mod.plugin"]},
)
