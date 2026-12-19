"""src/opt/use.py module."""

try:
    from opt.fast import dumps
except ImportError:
    def dumps(value):
        return str(value)
