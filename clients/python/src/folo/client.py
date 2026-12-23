"""The client of one controller."""

from __future__ import annotations

from ._operations import Operations


class FoloClient(Operations):
    """
    A FOLO controller's API. `url` is the controller's address, for example
    `http://192.0.2.10:8777`; `key` is a client key, which loopback doesn't
    need. The session stays the caller's, who closes it.
    """
