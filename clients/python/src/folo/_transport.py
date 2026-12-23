"""Requests and answers, for the generated methods (_operations.py)."""

from __future__ import annotations

import io
import json
from collections.abc import Mapping
from typing import Any, cast
from urllib.parse import quote

import aiohttp
from yarl import URL

from .errors import (
    FoloApiError,
    FoloAuthenticationError,
    FoloConnectionError,
    FoloResponseError,
)

DEFAULT_TIMEOUT = 10.0  # seconds
API = 'api/v1'


def _base(url: str) -> str:
    """A controller's address, checked, without a slash at its end."""
    parsed = URL(url)
    if parsed.scheme not in ('http', 'https') or not parsed.host:
        raise ValueError('the address must start with http:// or https:// and name a host')
    extra = parsed.path not in ('', '/') or parsed.query_string or parsed.fragment
    if extra or parsed.user is not None or parsed.password is not None:
        raise ValueError('the address must be scheme, host and port only')
    return str(parsed.origin())


def _segment(text: str) -> str:
    """A path parameter, percent-encoded."""
    if text in ('', '.', '..'):
        raise ValueError(f'{text!r} would name another path')
    return quote(text, safe='')


def _refusal(status: int, body: bytes) -> FoloApiError | FoloResponseError:
    """The error in an answer with an error status."""
    try:
        error = json.loads(body)['error']
        code, message, details = error['code'], error['message'], error.get('details')
    except (ValueError, KeyError, TypeError, AttributeError):
        return FoloResponseError(f"status {status} without the client API's error")
    kind = FoloAuthenticationError if status == 401 else FoloApiError
    known = cast('dict[str, Any]', details) if isinstance(details, dict) else {}
    return kind(status, str(code), str(message), known)


class Transport:
    """Sends the operations' requests over the caller's session."""

    def __init__(self, session: aiohttp.ClientSession, url: str, *, key: str | None = None) -> None:
        self._session = session
        self._url = _base(url)
        self._key = key

    def __repr__(self) -> str:
        return f'{type(self).__name__}({self._url!r})'

    @property
    def url(self) -> str:
        """The controller's address."""
        return self._url

    def _address(self, path: tuple[str, ...]) -> URL:
        joined = '/'.join(_segment(part) for part in path)
        return URL(f'{self._url}/{API}/{joined}', encoded=True)

    async def _request(
        self,
        method: str,
        path: tuple[str, ...],
        *,
        timeout: float,
        query: Mapping[str, str | int | bool] | None = None,
        body: Mapping[str, Any] | None = None,
        archive: bytes | None = None,
        if_match: int | None = None,
    ) -> bytes:
        url = self._address(path)
        if query:
            # JSON writes true and false as the API reads them
            url = url.with_query(
                {k: v if isinstance(v, str) else json.dumps(v) for k, v in query.items()}
            )
        headers: dict[str, str] = {}
        if self._key is not None:
            headers['Authorization'] = f'Bearer {self._key}'
        if if_match is not None:
            headers['If-Match'] = str(if_match)
        data: io.BytesIO | None = None
        if archive is not None:
            headers['Content-Type'] = 'application/zip'
            data = io.BytesIO(archive)
        elif method != 'GET':
            # Also without a body: the API asks for it on every change
            headers['Content-Type'] = 'application/json'
            if body is not None:
                data = io.BytesIO(json.dumps(body, allow_nan=False).encode())
        try:
            async with self._session.request(
                method,
                url,
                headers=headers,
                data=data,
                timeout=aiohttp.ClientTimeout(total=timeout),
                allow_redirects=False,  # one could send the key elsewhere
                raise_for_status=False,  # whatever the session does: the error is in the body
            ) as response:
                status, answer = response.status, await response.read()
        except TimeoutError as error:
            raise FoloConnectionError(f'{self._url} did not answer within {timeout:g} s') from error
        except (aiohttp.ClientError, OSError) as error:
            raise FoloConnectionError(f'{self._url}: {error}') from error
        if status >= 400:
            raise _refusal(status, answer)
        if not 200 <= status < 300:
            raise FoloResponseError(f'unexpected status {status}')
        return answer

    async def _send(self, method: str, path: tuple[str, ...], **request: Any) -> None:
        await self._request(method, path, **request)

    async def _fetch_bytes(self, method: str, path: tuple[str, ...], **request: Any) -> bytes:
        return await self._request(method, path, **request)

    async def _fetch_json(self, method: str, path: tuple[str, ...], **request: Any) -> Any:
        answer = await self._request(method, path, **request)
        try:
            return json.loads(answer)
        except ValueError as error:
            raise FoloResponseError('the answer is not JSON') from error
