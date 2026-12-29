"""The client of one controller."""

from __future__ import annotations

from collections.abc import Iterable

from ._operations import Operations
from ._transport import DEFAULT_TIMEOUT
from .live import LiveChannel


class FoloClient(Operations):
    """
    A FOLO controller's API. `url` is the controller's address, for example
    `http://192.0.2.10:8777`; `key` is a client key, which loopback doesn't
    need. The session stays the caller's, who closes it.
    """

    def live(self, topics: Iterable[str] = (), *, timeout: float = DEFAULT_TIMEOUT) -> LiveChannel:
        """The live channel with these topics, to open with `async with`."""
        return LiveChannel(self._session, self._address(('live',)), self._key, topics, timeout)
