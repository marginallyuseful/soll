"""src/resread/res.py module."""

import json
import pkgutil
from importlib.resources import files


def load_rates():
    return json.loads(files("resread").joinpath("rates.json").read_text())


def load_limits():
    return json.loads(pkgutil.get_data("resread", "limits.json"))
