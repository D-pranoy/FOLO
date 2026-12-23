"""What the library raises (docs/specs/client-library.md#errors)."""

from __future__ import annotations

from typing import Any


class FoloError(Exception):
    """The base of the library's errors."""


class FoloConnectionError(FoloError):
    """The controller can't be reached, the connection was lost, or no answer came in time."""


class FoloResponseError(FoloError):
    """An answer that the client API doesn't give."""


class FoloApiError(FoloError):
    """The controller refused a request."""

    def __init__(self, status: int, code: str, message: str, details: dict[str, Any]) -> None:
        super().__init__(f'{message} ({status} {code})')
        self.status = status
        self.code = code
        self.message = message
        self.details = details


class FoloAuthenticationError(FoloApiError):
    """The client key is missing, wrong or revoked."""
