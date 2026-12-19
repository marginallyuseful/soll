"""src/hiddenpkg/runner.py module."""


def build_value():
    parts = ["import hiddenpkg.hidden_mod as m", "VALUE = m.VALUE"]
    ns = {}
    exec("\n".join(parts), ns)
    return ns["VALUE"]
