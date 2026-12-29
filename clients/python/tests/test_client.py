"""
The client (docs/specs/client-library.md#client) against a fake controller
in this process: what it sends, and what it makes of the answers.
"""

from __future__ import annotations

import asyncio
import json
from collections.abc import Awaitable, Callable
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
)

KEY = 'folo_c_' + 'k' * 43
Handler = Callable[[web.Request], Awaitable[web.StreamResponse]]


def run[T](handler: Handler, use: Callable[[FoloClient], Awaitable[T]], key: str | None = KEY) -> T:
    """`use` with a client of a controller that answers every request with `handler`."""

    async def main() -> T:
        async def answer(request: web.Request) -> web.StreamResponse:
            return await handler(request)

        app = web.Application(client_max_size=4_000_000)
        app.router.add_route('*', '/{path:.*}', answer)
        async with TestServer(app) as server, aiohttp.ClientSession() as session:
            return await use(FoloClient(session, str(server.make_url('/')), key=key))

    return asyncio.run(main())


class Recorder:
    """Answers with `answer`, and keeps what was asked."""

    def __init__(self, answer: Any = None, status: int = 200) -> None:
        self.answer, self.status = answer, status
        self.method = self.path = ''
        self.headers: dict[str, str] = {}
        self.body = b''

    async def __call__(self, request: web.Request) -> web.Response:
        self.method, self.path = request.method, request.raw_path
        self.headers = dict(request.headers)
        self.body = await request.read()
        if isinstance(self.answer, bytes):
            return web.Response(body=self.answer, status=self.status)
        if self.answer is None:
            return web.Response(status=self.status)
        return web.json_response(self.answer, status=self.status)


def refusal(status: int, code: str, **details: Any) -> Recorder:
    return Recorder({'error': {'code': code, 'message': 'No.', 'details': details}}, status)


def test_reads_with_the_key() -> None:
    controller = Recorder({'zones': [], 'later': 1})
    zones = run(controller, lambda client: client.get_zones())
    assert (controller.method, controller.path) == ('GET', '/api/v1/zones')
    assert controller.headers['Authorization'] == f'Bearer {KEY}'
    # A field this version doesn't know survives (ADR-0042 D3)
    assert zones == {'zones': [], 'later': 1}


def test_needs_no_key() -> None:
    controller = Recorder({'status': 'ok'})
    run(controller, lambda client: client.get_health(), key=None)
    assert 'Authorization' not in controller.headers


def test_encodes_path_parameters() -> None:
    controller = Recorder({'show': {}, 'results': []})
    run(
        controller,
        lambda client: client.apply_scene('folo/core:a b%', {'zone': 'z1'}, if_match=12),
    )
    assert controller.path == '/api/v1/scenes/folo%2Fcore%3Aa%20b%25/apply'
    assert controller.headers['If-Match'] == '12'
    assert controller.headers['Content-Type'] == 'application/json'
    assert json.loads(controller.body) == {'zone': 'z1'}


@pytest.mark.parametrize('name', ['', '.', '..'])
def test_refuses_ids_that_name_another_path(name: str) -> None:
    controller = Recorder({})
    with pytest.raises(ValueError, match='another path'):
        run(controller, lambda client: client.get_zone(name))
    assert controller.path == ''


def test_a_change_without_a_body_is_still_json() -> None:
    controller = Recorder({'zone': 'z1', 'active': True, 'conflicts': []})
    run(controller, lambda client: client.activate_zone('z1'))
    assert controller.headers['Content-Type'] == 'application/json'
    assert controller.body == b''


def test_sends_archives_and_queries() -> None:
    controller = Recorder({'id': 'a/b'}, status=201)
    archive = b'PK' * 1_000_000
    run(controller, lambda client: client.install_pack(archive, replace=True))
    assert controller.path == '/api/v1/library/packs?replace=true'
    assert controller.headers['Content-Type'] == 'application/zip'
    assert controller.body == archive


def test_answers_without_json() -> None:
    assert run(Recorder(status=204), lambda client: client.delete_zone('z1')) is None
    assert run(Recorder(b'\x89PNG'), lambda client: client.get_source_media_art('s')) == b'\x89PNG'


def test_refusals() -> None:
    with pytest.raises(FoloApiError) as caught:
        run(
            refusal(412, 'revision_mismatch', revision=7),
            lambda client: client.put_zone('z1', {'id': 'z1'}, if_match=6),  # type: ignore[typeddict-item]
        )
    error = caught.value
    assert (error.status, error.code, error.message) == (412, 'revision_mismatch', 'No.')
    assert error.details == {'revision': 7}
    assert not isinstance(error, FoloAuthenticationError)
    with pytest.raises(FoloAuthenticationError) as refused:
        run(refusal(401, 'unauthorized'), lambda client: client.get_info())
    assert KEY not in str(refused.value)


@pytest.mark.parametrize(
    'controller',
    [
        Recorder(b'<html>', 200),
        Recorder(b'<html>', 502),
        Recorder([], 500),
        Recorder({'error': 'text'}, 400),
        Recorder(None, 304),
    ],
)
def test_answers_that_are_not_the_api(controller: Recorder) -> None:
    with pytest.raises(FoloResponseError):
        run(controller, lambda client: client.get_info())


def test_a_session_that_raises_for_status() -> None:
    async def refuse(request: web.Request) -> web.Response:
        return await refusal(401, 'unauthorized', why='revoked')(request)

    async def main() -> None:
        app = web.Application()
        app.router.add_get('/api/v1/info', refuse)
        async with (
            TestServer(app) as server,
            aiohttp.ClientSession(raise_for_status=True) as session,
        ):
            await FoloClient(session, str(server.make_url('/')), key=KEY).get_info()

    with pytest.raises(FoloAuthenticationError) as caught:
        asyncio.run(main())
    assert (caught.value.code, caught.value.details) == ('unauthorized', {'why': 'revoked'})


def test_follows_no_redirect() -> None:
    asked: list[str] = []

    async def elsewhere(request: web.Request) -> web.Response:
        asked.append(request.path)
        raise web.HTTPFound('/other')

    with pytest.raises(FoloResponseError):
        run(elsewhere, lambda client: client.get_info())
    assert asked == ['/api/v1/info']


def test_no_answer_in_time() -> None:
    async def slow(_: web.Request) -> web.Response:
        await asyncio.sleep(5)
        return web.Response()

    with pytest.raises(FoloConnectionError, match=r'within 0\.05 s'):
        run(slow, lambda client: client.get_info(timeout=0.05))


def test_nothing_listens(unused_tcp_port: int) -> None:
    async def main() -> None:
        async with aiohttp.ClientSession() as session:
            await FoloClient(session, f'http://127.0.0.1:{unused_tcp_port}').get_info()

    with pytest.raises(FoloConnectionError):
        asyncio.run(main())


@pytest.mark.parametrize(
    'url',
    [
        '',
        'folo.example:8777',
        'ftp://folo.example',
        'http://folo.example/api/v1',
        'http://a:b@folo',
    ],
)
def test_refuses_other_addresses(url: str) -> None:
    async def main() -> None:
        async with aiohttp.ClientSession() as session:
            FoloClient(session, url)

    with pytest.raises(ValueError, match='address'):
        asyncio.run(main())


def test_keeps_the_key_out_of_its_repr() -> None:
    async def main() -> str:
        async with aiohttp.ClientSession() as session:
            return repr(FoloClient(session, 'http://[2001:db8::1]:8777/', key=KEY))

    assert asyncio.run(main()) == "FoloClient('http://[2001:db8::1]:8777')"
