"""
The live channel, GET /api/v1/live (docs/specs/client-library.md#live-channel):
JSON messages as their types, and the binary frames with their topics.
"""

from __future__ import annotations

import asyncio
import json
import struct
from collections.abc import Iterable, Mapping
from dataclasses import dataclass
from types import TracebackType
from typing import Any, Literal, Self, cast

import aiohttp
from yarl import URL

from . import models
from .errors import (
    FoloApiError,
    FoloAuthenticationError,
    FoloConnectionError,
    FoloResponseError,
)

MAX_TOPICS = 64
HEARTBEAT = 30.0  # seconds between pings
# The largest surface as rgbf32 stays well below it
MAX_MESSAGE = 16 * 1024 * 1024
POLICY_VIOLATION = 1008
MAX_INDEX = 0xFFFF

# docs/specs/source-link.md#surface-frames and #signal-frames
FORMAT_VERSION = 1
FLAG_LZ4 = 0b01
CHANNELS = 3
# magic, version, pixel format, flags, reserved, index, width, height, reserved,
# sequence, timestamp
_SURFACE = struct.Struct('<4sBBBBHHHHIQ')
# magic, version, reserved, index, count, reserved, sequence, timestamp
_SIGNAL = struct.Struct('<4sBBHHHIQ')

type PixelFormat = Literal['rgb8', 'rgb16', 'rgbf32']
_PIXEL_FORMATS: dict[int, tuple[PixelFormat, int]] = {
    1: ('rgb8', 1),
    2: ('rgb16', 2),
    3: ('rgbf32', 4),
}


@dataclass(frozen=True, slots=True)
class SurfaceFrame:
    """The colours of a `surface:<id>` or `target:<id>` topic."""

    topic: str
    width: int
    height: int  # 1 for a strip
    pixel_format: PixelFormat
    sequence: int
    timestamp_us: int
    # Red, green and blue of each cell, row by row, little-endian
    payload: bytes


@dataclass(frozen=True, slots=True)
class SignalFrame:
    """The values of a `spectrum:<source>` topic."""

    topic: str
    sequence: int
    timestamp_us: int
    values: tuple[float, ...]


type LiveMessage = (
    models.LiveStatusMessage
    | models.LiveLevelsMessage
    | models.LiveConfigChangedMessage
    | models.LiveEventMessage
    | SurfaceFrame
    | SignalFrame
)
_MESSAGE_TYPES = ('status', 'levels', 'config_changed', 'event')


def parse_frame(data: bytes, topics: Mapping[int, str]) -> SurfaceFrame | SignalFrame | None:
    """
    A frame with the topic its index stands for. None for one to skip: of a
    kind or a version this library doesn't know, or of no topic.
    """
    if len(data) < 5:
        raise FoloResponseError('a frame shorter than its kind and version')
    magic, version = data[:4], data[4]
    if magic not in (b'FOLS', b'FOLG') or version != FORMAT_VERSION:
        return None
    return _surface(data, topics) if magic == b'FOLS' else _signal(data, topics)


def _surface(data: bytes, topics: Mapping[int, str]) -> SurfaceFrame | None:
    if len(data) < _SURFACE.size:
        raise FoloResponseError('a surface frame shorter than its header')
    _, _, code, flags, _, index, width, height, _, sequence, timestamp = _SURFACE.unpack_from(data)
    known = _PIXEL_FORMATS.get(code)
    topic = topics.get(index)
    if known is None or topic is None:
        return None
    if flags & FLAG_LZ4:
        raise FoloResponseError('a compressed frame, which the live channel never has')
    pixel_format, size = known
    payload = data[_SURFACE.size :]
    if len(payload) != width * height * CHANNELS * size:
        raise FoloResponseError(f'{len(payload)} bytes for {width} x {height} cells')
    return SurfaceFrame(topic, width, height, pixel_format, sequence, timestamp, payload)


def _signal(data: bytes, topics: Mapping[int, str]) -> SignalFrame | None:
    if len(data) < _SIGNAL.size:
        raise FoloResponseError('a signal frame shorter than its header')
    _, _, _, index, count, _, sequence, timestamp = _SIGNAL.unpack_from(data)
    topic = topics.get(index)
    if topic is None:
        return None
    if len(data) != _SIGNAL.size + 4 * count:
        raise FoloResponseError(f'{len(data) - _SIGNAL.size} bytes for {count} values')
    values = struct.unpack_from(f'<{count}f', data, _SIGNAL.size)
    return SignalFrame(topic, sequence, timestamp, values)


def _topics(topics: Iterable[str]) -> list[str]:
    if isinstance(topics, str):
        raise TypeError('topics is a list of topics, not one topic')
    listed = list(topics)
    if len(listed) > MAX_TOPICS:
        raise ValueError(f'at most {MAX_TOPICS} topics')
    return listed


class LiveChannel:
    """
    One connection, from `FoloClient.live`: `async with` opens and closes it,
    `async for` gives its messages. A lost connection raises
    `FoloConnectionError`; the caller opens another and reads the state again.
    """

    def __init__(
        self,
        session: aiohttp.ClientSession,
        url: URL,
        key: str | None,
        topics: Iterable[str],
        timeout: float,
    ) -> None:
        self._session = session
        self._url = url
        self._key = key
        self._first = _topics(topics)
        self._timeout = timeout
        self._socket: aiohttp.ClientWebSocketResponse | None = None
        self._closing = False
        self._wanted: set[str] = set()
        self._by_index: dict[int, str] = {}

    def __repr__(self) -> str:
        return f'{type(self).__name__}({str(self._url)!r})'

    async def __aenter__(self) -> Self:
        if self._socket is not None:
            raise RuntimeError('a live channel is opened once')
        headers = {} if self._key is None else {'Authorization': f'Bearer {self._key}'}
        try:
            async with asyncio.timeout(self._timeout):
                self._socket = await self._session.ws_connect(
                    self._url, headers=headers, heartbeat=HEARTBEAT, max_msg_size=MAX_MESSAGE
                )
        # Its base, which a session with raise_for_status raises instead of WSServerHandshakeError
        except aiohttp.ClientResponseError as error:
            if error.status < 400:
                raise FoloResponseError(f'status {error.status} instead of a WebSocket') from error
            kind = FoloAuthenticationError if error.status == 401 else FoloApiError
            raise kind(error.status, '', 'the live channel was refused', {}) from error
        except TimeoutError as error:
            raise FoloConnectionError(f'no live channel within {self._timeout:g} s') from error
        except (aiohttp.ClientError, OSError) as error:
            raise FoloConnectionError(f'{self._url}: {error}') from error
        try:
            if self._first:
                await self.subscribe(self._first)
        except BaseException:
            await self.close()
            raise
        return self

    async def __aexit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        await self.close()

    async def close(self) -> None:
        """Closes the channel, which ends an iteration over it."""
        self._closing = True
        if self._socket is not None:
            await self._socket.close()

    async def subscribe(self, topics: Iterable[str]) -> None:
        """Adds topics, for example `status` or `surface:<id>`."""
        added = _topics(topics)
        self._wanted.update(added)
        await self._send({'subscribe': added})

    async def unsubscribe(self, topics: Iterable[str]) -> None:
        """Removes topics; their frames still on the way are dropped."""
        removed = _topics(topics)
        self._wanted.difference_update(removed)
        self._by_index = {i: t for i, t in self._by_index.items() if t in self._wanted}
        await self._send({'unsubscribe': removed})

    def __aiter__(self) -> Self:
        return self

    async def __anext__(self) -> LiveMessage:
        socket = self._opened()
        while True:
            message = await socket.receive()
            if message.type is aiohttp.WSMsgType.TEXT:
                found = self._message(cast(str, message.data))
            elif message.type is aiohttp.WSMsgType.BINARY:
                found = parse_frame(cast(bytes, message.data), self._by_index)
            elif self._closing:
                raise StopAsyncIteration
            else:
                raise self._lost(message)
            if found is not None:
                return found

    def _opened(self) -> aiohttp.ClientWebSocketResponse:
        if self._socket is None:
            raise RuntimeError('open the live channel with `async with` first')
        return self._socket

    async def _send(self, message: dict[str, Any]) -> None:
        try:
            await self._opened().send_str(json.dumps(message))
        except (aiohttp.ClientError, OSError) as error:
            raise FoloConnectionError(f'the live channel was lost: {error}') from error

    def _lost(self, message: aiohttp.WSMessage) -> FoloConnectionError:
        if message.type is aiohttp.WSMsgType.CLOSE:
            reason = f': {message.extra}' if message.extra else ''
            refused = ' (a message was refused)' if message.data == POLICY_VIOLATION else ''
            return FoloConnectionError(
                f'the controller closed the live channel with {message.data}{refused}{reason}'
            )
        return FoloConnectionError('the live channel was lost')

    def _message(self, text: str) -> LiveMessage | None:
        """A JSON message; None for `subscribed` and for types this library doesn't know."""
        try:
            message = json.loads(text)
            kind, data = message['type'], message['data']
        except (ValueError, KeyError, TypeError) as error:
            raise FoloResponseError('a live message that is not {type, data}') from error
        if kind == 'subscribed':
            self._subscribed(data)
            return None
        if kind not in _MESSAGE_TYPES:
            return None
        if not isinstance(data, dict):
            raise FoloResponseError(f'a {kind} message without its data')
        return cast('LiveMessage', message)

    def _subscribed(self, data: Any) -> None:
        try:
            indexes = {topic: entry.get('index') for topic, entry in data['topics'].items()}
        except (KeyError, TypeError, AttributeError) as error:
            raise FoloResponseError('a subscribed message without its topics') from error
        for topic, index in indexes.items():
            if index is None:
                continue
            if type(index) is not int or not 0 <= index <= MAX_INDEX:
                raise FoloResponseError(f'{index!r} is not a frame index')
            # The index may have been another topic's until now
            self._by_index.pop(index, None)
            if topic in self._wanted:
                self._by_index[index] = topic
