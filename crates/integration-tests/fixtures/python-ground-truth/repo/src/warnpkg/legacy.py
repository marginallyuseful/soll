"""src/warnpkg/legacy.py module."""

import warnings


def old():
    warnings.warn("old is deprecated", DeprecationWarning, stacklevel=2)
    return 1
