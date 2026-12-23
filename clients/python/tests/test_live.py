"""
The live channel (docs/specs/client-library.md#live-channel) against a fake
controller in this process, and the frames in specs/fixtures/.
"""

from __future__ import annotations

import asyncio
import json
from collections.abc import Awaitable, Callable
from pathlib import Path
from typing import Any

import aiohttp
import pytest
from aiohttp import web
from aiohttp.test_utils import TestServer

from folo import (
    FoloApiError,
    FoloAuthenticationError,
    FoloClient,
    FoloConnectionError,
    FoloResponseError,
    LiveMessage,
    SignalFrame,
    SurfaceFrame,
)
from folo.live import parse_frame

FIXTURES = Path(__file__).resolve().parents[3] / 'specs' / 'fixtures'
SURFACE = (FIXTURES / 'surfaceFrame--rgb8.fols').read_bytes()  # index 0
SIGNAL = (FIXTURES / 'signalFrame--beat.folg').read_bytes()  # index 0
KEY = 'folo_c_' + 'k' * 43
STATUS: dict[str, Any] = {'type': 'status', 'data': {'sources': {}, 'zones': {}, 'providers': {}}}

type Script = Callable[[web.WebSocketResponse], Awaitable[None]]


def subscribed(**topics: dict[str, int]) -> dict[str, Any]:
    """A `subscribed` message; `surface_a` stands for the topic `surface:a`."""
    named = {name.replace('_', ':'): entry for name, entry in topics.items()}
    return {'type': 'subscribed', 'data': {'topics': named}}


def run(
    script: Script, use: Callable[[FoloClient], Awaitable[None]], key: str | None = None
) -> str:
    """`use` with a client of a controller whose live channel follows `script`; the key it got."""
    got: list[str] = []

    async def live(request: web.Request) -> web.WebSocketResponse:
        got.append(request.headers.get('Authorization', ''))
        socket = web.WebSocketResponse()
        await socket.prepare(request)
        await script(socket)
        return socket

    async def main() -> None:
        app = web.Application()
        app.router.add_get('/api/v1/live', live)
        async with (
            asyncio.timeout(10),
            TestServer(app) as server,
            aiohttp.ClientSession() as session,
        ):
            await use(FoloClient(session, str(server.make_url('/')), key=key))

    asyncio.run(main())
    return got[0]


async def until_closed(socket: web.WebSocketResponse) -> None:
    async for _ in socket:
        pass


def test_messages_and_frames_with_their_topics() -> None:
    async def script(socket: web.WebSocketResponse) -> None:
        assert await socket.receive_json() == {'subscribe': ['status', 'surface:a']}
        await socket.send_json(subscribed(status={}, surface_a={'index': 0}))
        await socket.send_json({'type': 'later', 'data': {}})
        await socket.send_json(STATUS)
        await socket.send_bytes(b'FOLX\x01 a kind of its own')
        await socket.send_bytes(SURFACE)
        await until_closed(socket)

    async def use(client: FoloClient) -> None:
        async with client.live(['status', 'surface:a']) as live:
            assert await anext(live) == STATUS
            frame = await anext(live)
            assert isinstance(frame, SurfaceFrame)
            assert (frame.topic, frame.width, frame.height) == ('surface:a', 4, 1)
            assert (frame.pixel_format, len(frame.payload)) == ('rgb8', 12)

    assert run(script, use, key=KEY) == f'Bearer {KEY}'


def test_an_index_given_to_another_topic() -> None:
    async def script(socket: web.WebSocketResponse) -> None:
        await socket.receive_json()
        await socket.send_json(subscribed(surface_a={'index': 0}))
        await socket.send_bytes(SURFACE)
        assert await socket.receive_json() == {'unsubscribe': ['surface:a']}
        await socket.send_bytes(SURFACE)  # still on its way: dropped
        assert await socket.receive_json() == {'subscribe': ['spectrum:local']}
        await socket.send_json(subscribed(spectrum_local={'index': 0}))
        await socket.send_bytes(SIGNAL)
        await until_closed(socket)

    async def use(client: FoloClient) -> None:
        async with client.live(['surface:a']) as live:
            assert isinstance(await anext(live), SurfaceFrame)
            await live.unsubscribe(['surface:a'])
            await live.subscribe(['spectrum:local'])
            frame = await anext(live)
            assert isinstance(frame, SignalFrame)
            assert (frame.topic, len(frame.values)) == ('spectrum:local', 5)

    run(script, use)


def test_a_subscription_dropped_before_its_answer() -> None:
    async def script(socket: web.WebSocketResponse) -> None:
        await socket.receive_json()
        await socket.receive_json()
        await socket.send_json(subscribed(surface_a={'index': 0}))
        await socket.send_bytes(SURFACE)
        await socket.send_json(STATUS)
        await until_closed(socket)

    async def use(client: FoloClient) -> None:
        async with client.live(['surface:a']) as live:
            await live.unsubscribe(['surface:a'])
            assert await anext(live) == STATUS

    run(script, use)


def test_closing_ends_the_iteration() -> None:
    async def use(client: FoloClient) -> None:
        async with client.live() as live:

            async def collect() -> list[LiveMessage]:
                return [message async for message in live]

            waiting = asyncio.create_task(collect())
            await asyncio.sleep(0.05)
            await live.close()
            assert await waiting == []

    run(until_closed, use)


def test_the_controller_closes() -> None:
    async def script(socket: web.WebSocketResponse) -> None:
        await socket.receive()
        await socket.close(code=1008, message=b'unknown topic')

    async def use(client: FoloClient) -> None:
        async with client.live(['nonsense']) as live:
            with pytest.raises(FoloConnectionError, match=r'1008 .*unknown topic'):
                await anext(live)

    run(script, use)


@pytest.mark.parametrize(
    'text', ['not JSON', '[]', '{"type": "status"}', '{"type": "status", "data": 1}']
)
def test_malformed_messages(text: str) -> None:
    async def script(socket: web.WebSocketResponse) -> None:
        await socket.send_str(text)
        await until_closed(socket)

    async def use(client: FoloClient) -> None:
        async with client.live() as live:
            with pytest.raises(FoloResponseError):
                await anext(live)

    run(script, use)


@pytest.mark.parametrize('index', ['0', [], {}, True, 1.5, -1, 65536])
def test_malformed_indexes(index: Any) -> None:
    async def script(socket: web.WebSocketResponse) -> None:
        await socket.receive_json()
        await socket.send_json(subscribed(surface_a={'index': index}))
        await until_closed(socket)

    async def use(client: FoloClient) -> None:
        async with client.live(['surface:a']) as live:
            with pytest.raises(FoloResponseError, match='frame index'):
                await anext(live)

    run(script, use)


@pytest.mark.parametrize('raising', [False, True])
@pytest.mark.parametrize(('status', 'kind'), [(401, FoloAuthenticationError), (403, FoloApiError)])
def test_refused_upgrades(status: int, kind: type[FoloApiError], raising: bool) -> None:
    async def refuse(_: web.Request) -> web.Response:
        return web.json_response({}, status=status)

    async def main() -> None:
        app = web.Application()
        app.router.add_get('/api/v1/live', refuse)
        async with (
            TestServer(app) as server,
            aiohttp.ClientSession(raise_for_status=raising) as session,
            FoloClient(session, str(server.make_url('/')), key=KEY).live(),
        ):
            pass

    with pytest.raises(kind) as caught:
        asyncio.run(main())
    assert (caught.value.status, caught.value.code) == (status, '')


def test_the_key_stays_at_its_origin() -> None:
    seen: list[str | None] = []

    async def other(request: web.Request) -> web.Response:
        seen.append(request.headers.get('Authorization'))
        return web.Response(status=403)

    async def main() -> None:
        elsewhere = web.Application()
        elsewhere.router.add_get('/live', other)
        async with TestServer(elsewhere) as second:

            async def redirect(_: web.Request) -> web.Response:
                raise web.HTTPFound(second.make_url('/live'))

            app = web.Application()
            app.router.add_get('/api/v1/live', redirect)
            async with (
                TestServer(app) as server,
                aiohttp.ClientSession() as session,
                FoloClient(session, str(server.make_url('/')), key=KEY).live(),
            ):
                pass

    with pytest.raises(FoloApiError):
        asyncio.run(main())
    assert seen == [None]


def test_topics_are_checked() -> None:
    async def main() -> None:
        async with aiohttp.ClientSession() as session:
            client = FoloClient(session, 'http://127.0.0.1:1')
            with pytest.raises(TypeError):
                client.live('status')
            with pytest.raises(ValueError, match='64'):
                client.live(f'zone:{i}' for i in range(65))
            with pytest.raises(FoloConnectionError):
                async with client.live(['status']):
                    pass

    asyncio.run(main())


def test_malformed_frames() -> None:
    topics = {0: 'surface:a'}
    for data in (b'', SURFACE[:20], SURFACE[:-1], SIGNAL[:20], SIGNAL + b'\0'):
        with pytest.raises(FoloResponseError):
            parse_frame(data, topics)
    compressed = bytearray(SURFACE)
    compressed[6] |= 1
    with pytest.raises(FoloResponseError, match='compressed'):
        parse_frame(bytes(compressed), topics)


def test_frames_to_skip() -> None:
    newer = bytearray(SURFACE)
    newer[4] = 2
    assert parse_frame(bytes(newer), {0: 'surface:a'}) is None
    unknown_format = bytearray(SURFACE)
    unknown_format[5] = 9
    assert parse_frame(bytes(unknown_format), {0: 'surface:a'}) is None
    assert parse_frame(SURFACE, {}) is None


def test_the_json_fixtures_pass_through() -> None:
    names = {
        'status': 'status',
        'levels': 'levels',
        'configChanged': 'config_changed',
        'event': 'event',
    }
    messages = [json.loads((FIXTURES / f'{name}.json').read_text('utf-8')) for name in names]
    assert [message['type'] for message in messages] == list(names.values())

    async def script(socket: web.WebSocketResponse) -> None:
        for message in messages:
            await socket.send_json(message)
        await until_closed(socket)

    async def use(client: FoloClient) -> None:
        async with client.live() as live:
            assert [await anext(live) for _ in messages] == messages

    run(script, use)
