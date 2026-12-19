"""tests/test_state_a.py module."""

from sharedstate import state


def test_sets_the_state():
    state.COUNTER = 2
    assert state.COUNTER is not None
