"""
The Python client library (clients/python, docs/specs/client-library.md)
against its contract: the generated code covers every operation, and, with
FOLO_NODE naming a `folo` binary (CI's contracts job), a real node's answers
have the fields the types promise.
"""

from __future__ import annotations

import asyncio
import inspect
import os
from collections.abc import Awaitable, Callable
from pathlib import Path
from typing import (
    Any,
    Literal,
    NotRequired,
    TypeAliasType,
    cast,
    get_args,
    get_origin,
    is_typeddict,
)
from typing import get_type_hints as hints

import aiohttp
import pytest
import yaml

from folo import FoloApiError, FoloClient, SignalFrame, SurfaceFrame, models
from scripts import client_library, conformance, contracts

NODE = os.environ.get('FOLO_NODE')


def problems(value: Any, kind: Any, where: str = 'answer') -> list[str]:
    """Where a JSON value isn't what a type of folo.models says; unknown fields are fine."""
    if isinstance(kind, TypeAliasType):
        return problems(value, kind.__value__, where)
    if kind is Any:
        return []
    if is_typeddict(kind):
        if not isinstance(value, dict):
            return [f'{where} is not an object']
        found: list[str] = []
        for key, field in hints(kind, include_extras=True).items():
            optional = get_origin(field) is NotRequired
            if key in value:
                inner = get_args(field)[0] if optional else field
                found += problems(value[key], inner, f'{where}.{key}')
            elif not optional:
                found.append(f'{where}.{key} is missing')
        return found
    origin, args = get_origin(kind), get_args(kind)
    if origin is Literal:
        return [] if value in args else [f'{where} is {value!r}']
    if origin is list:
        if not isinstance(value, list):
            return [f'{where} is not a list']
        items = cast('list[Any]', value)
        return [p for i, item in enumerate(items) for p in problems(item, args[0], f'{where}[{i}]')]
    if origin is dict:
        if not isinstance(value, dict):
            return [f'{where} is not an object']
        entries = cast('dict[str, Any]', value)
        return [p for k, item in entries.items() for p in problems(item, args[1], f'{where}.{k}')]
    if args:  # a union: one of its types fits
        each = [problems(value, one, where) for one in args]
        return [] if any(not found for found in each) else min(each, key=len)
    if kind is float:
        kind = (int, float)
    return [] if isinstance(value, kind) else [f'{where} is {value!r}, not {kind}']


def test_the_shape_check_notices() -> None:
    good: dict[str, Any] = {'zone': 'z', 'active': True, 'conflicts': [], 'later': 1}
    assert problems(good, models.ZoneActivation) == []
    bad = {'zone': 1, 'conflicts': ['a', 2]}
    assert len(problems(bad, models.ZoneActivation)) == 3


def test_a_method_for_every_operation() -> None:
    document = yaml.safe_load(contracts.OPENAPI.read_text(encoding='utf-8'))
    wanted = {
        operation['operationId'].lower()
        for item in document['paths'].values()
        for method, operation in item.items()
        if method in client_library.METHODS and 'websockets' not in operation['tags']
    }
    methods = {
        name.replace('_', '')
        for name, _ in inspect.getmembers(FoloClient, inspect.iscoroutinefunction)
        if not name.startswith('_')
    }
    assert methods == wanted


def test_fields_with_defaults_are_there_unless_only_sent() -> None:
    zone = hints(models.Zone, include_extras=True)
    assert get_origin(zone['active']) is not NotRequired
    request = hints(models.ActivateRequest, include_extras=True)
    assert get_origin(request['take_over']) is NotRequired


def with_node(use: Callable[[FoloClient], Awaitable[None]]) -> None:
    assert NODE is not None

    async def main(url: str) -> None:
        async with aiohttp.ClientSession() as session:
            await use(FoloClient(session, url.removesuffix('/api/v1')))

    with conformance.own_node(Path(NODE)) as url:
        asyncio.run(main(url))


@pytest.mark.skipif(NODE is None, reason='FOLO_NODE names no folo binary')
def test_a_node_answers_as_the_types_say() -> None:
    async def use(client: FoloClient) -> None:
        assert problems(await client.get_health(), models.Health) == []
        assert problems(await client.get_state(), models.State) == []
        assert problems(await client.get_system(), models.SystemSettings) == []
        assert problems(await client.get_node_status(), models.NodeStatus) == []
        assert problems(await client.get_logs(lines=5), models.LogLines) == []
        assert problems(await client.get_library_items(), list[models.LibraryItem]) == []
        assert problems(await client.get_packs(), list[models.PackInfo]) == []
        assert problems(await client.get_pack('folo/core'), models.PackManifest) == []
        assert (await client.export_pack('folo/core')).startswith(b'PK')

        # A zone, from adding it to removing it
        state = await client.get_state()
        before = len(state['zones']['zones'])
        blank: models.NewZone = {'name': 'Library test', 'active': False}
        zone = await client.create_zone(blank)
        assert problems(zone, models.Zone) == []
        revision = (await client.get_zones())['revision']
        zone['name'] = 'Renamed'
        assert (await client.put_zone(zone['id'], zone, if_match=revision))['name'] == 'Renamed'
        with pytest.raises(FoloApiError) as stale:
            await client.put_zone(zone['id'], zone, if_match=revision)
        assert stale.value.code == 'revision_mismatch'
        assert stale.value.details['revision'] > revision
        assert problems(await client.activate_zone(zone['id']), models.ZoneActivation) == []
        await client.delete_zone(zone['id'])
        assert len((await client.get_zones())['zones']) == before
        with pytest.raises(FoloApiError) as missing:
            await client.get_zone('a/b ü')
        assert missing.value.code == 'not_found'

    with_node(use)


@pytest.mark.skipif(NODE is None, reason='FOLO_NODE names no folo binary')
def test_a_nodes_live_channel() -> None:
    async def use(client: FoloClient) -> None:
        async with asyncio.timeout(20), client.live(['status', 'surface:none']) as live:
            status = await anext(live)
            assert not isinstance(status, SurfaceFrame | SignalFrame)
            assert status['type'] == 'status'
            assert problems(status, models.LiveStatusMessage) == []

            blank: Any = {'name': 'Library test', 'active': False}
            zone = await client.create_zone(blank)
            seen: set[str] = set()
            while not {'config_changed', 'status'} <= seen:
                message = await anext(live)
                assert not isinstance(message, SurfaceFrame | SignalFrame)
                assert problems(message, models.LiveServerMessage) == []
                if message['type'] == 'config_changed':
                    assert message['data']['document'] == 'zones'
                elif message['type'] == 'status' and zone['id'] not in message['data']['zones']:
                    continue
                seen.add(message['type'])

    with_node(use)
