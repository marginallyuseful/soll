"""tests/test_state_b.py module."""

from sharedstate import state


def test_sees_the_state_of_another_file():
    assert state.COUNTER == 2
