"""
The conformance harness (scripts/conformance.py, RB-02 step 5): the example
messages in specs/fixtures/ conform, and the harness notices messages,
frames and API responses that don't.
"""

from __future__ import annotations

import json
import os
import shutil
import struct
import subprocess
import sys
import threading
import tomllib
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

import pytest

from scripts import conformance, schemathesis_hooks

ROOT = Path(__file__).resolve().parent.parent


def test_fixtures_cover_every_message() -> None:
    covered = {conformance.message_of(p) for p in conformance.message_files(conformance.FIXTURES)}
    assert set(conformance.message_names()) <= covered


def test_fixtures_conform() -> None:
    assert conformance.check_messages(conformance.FIXTURES) == []


def write(folder: Path, name: str, payload: object) -> Path:
    path = folder / name
    path.write_text(json.dumps(payload), encoding='utf-8')
    return path


def test_bad_messages_are_caught(tmp_path: Path) -> None:
    fixture = json.loads((conformance.FIXTURES / 'config.apply.json').read_text(encoding='utf-8'))
    del fixture['params']['publish']
    write(tmp_path, 'config.apply--no-publish.json', fixture)
    write(tmp_path, 'subscribe--bad-topic.json', {'subscribe': ['nonsense topic']})
    write(tmp_path, 'nothing.json', {})
    problems = conformance.check_messages(tmp_path)
    assert any('config.apply--no-publish' in p and 'publish' in p for p in problems)
    assert any('subscribe--bad-topic' in p for p in problems)
    assert any('nothing.json: no AsyncAPI message' in p for p in problems)


def test_bad_frames_are_caught() -> None:
    good = (conformance.FIXTURES / 'surfaceFrame--rgb8.fols').read_bytes()
    assert conformance.check_frame(good, 'surface') == []
    assert any('magic' in p for p in conformance.check_frame(b'XXXX' + good[4:], 'surface'))
    assert any('payload' in p for p in conformance.check_frame(good[:-3], 'surface'))
    assert any(
        'reserved' in p for p in conformance.check_frame(good[:7] + b'\x01' + good[8:], 'surface')
    )
    signal = struct.pack('<4sBBHHHIQ', b'FOLG', 1, 0, 0, 2, 0, 1, 1) + struct.pack('<f', 1.0)
    assert any('payload' in p for p in conformance.check_frame(signal, 'signal'))


def test_bad_screen_frames_are_caught() -> None:
    good = (conformance.FIXTURES / 'screenFrame--rgb8.folc').read_bytes()
    assert conformance.check_frame(good, 'screen') == []
    assert any('magic' in p for p in conformance.check_frame(b'XXXX' + good[4:], 'screen'))
    assert any('payload' in p for p in conformance.check_frame(good[:-3], 'screen'))
    assert any(
        'flags' in p for p in conformance.check_frame(good[:6] + b'\x08' + good[7:], 'screen')
    )
    assert any(
        'reserved' in p for p in conformance.check_frame(good[:7] + b'\x01' + good[8:], 'screen')
    )
    # Bars of 3 + 3 rows leave none of the 6 rows
    bars = struct.pack('<HHHH', 3, 3, 0, 0)
    assert any(
        'no row' in p for p in conformance.check_frame(good[:28] + bars + good[36:], 'screen')
    )
    bars = struct.pack('<HHHH', 0, 0, 4, 4)
    assert any(
        'no column' in p for p in conformance.check_frame(good[:28] + bars + good[36:], 'screen')
    )
    # Larger than the 480 x 270 the agent sends
    wide = struct.pack('<4sBBBBHHHHIQ', b'FOLC', 1, 1, 0, 0, 0, 481, 270, 0, 0, 0)
    problems = conformance.check_frame(wide + bytes(8) + bytes(481 * 270 * 3), 'screen')
    assert any('wider than 480' in p for p in problems)
    tall = struct.pack('<4sBBBBHHHHIQ', b'FOLC', 1, 1, 0, 0, 0, 270, 480, 0, 0, 0)
    assert any(
        'higher than 270' in p
        for p in conformance.check_frame(tall + bytes(8) + bytes(270 * 480 * 3), 'screen')
    )


class Stub(BaseHTTPRequestHandler):
    """Just /api/v1/health; `health` is what it answers."""

    health: object = {'status': 'ok'}

    def log_message(self, format: str, *args: object) -> None:
        pass

    def reply(self, status: int, body: object) -> None:
        data = json.dumps(body).encode()
        self.send_response(status)
        if status == 405:
            self.send_header('Allow', 'GET')
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self) -> None:
        if self.path.split('?')[0] == '/api/v1/health':
            self.reply(200, self.health)
        else:
            self.reply(404, {'error': {'code': 'not_found', 'message': 'Not found'}})

    def other(self) -> None:
        self.reply(405, {'error': {'code': 'method_not_allowed', 'message': 'Not allowed'}})

    def __getattr__(self, name: str) -> object:
        # Every other method, including ones http.server doesn't know (it would answer 501)
        if name.startswith('do_'):
            return self.other
        raise AttributeError(name)


def serve(health: object) -> Iterator[str]:
    handler = type('Handler', (Stub,), {'health': health})
    server = ThreadingHTTPServer(('127.0.0.1', 0), handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f'http://127.0.0.1:{server.server_address[1]}/api/v1'
    finally:
        server.shutdown()
        server.server_close()


def run_api(url: str) -> subprocess.CompletedProcess[str]:
    env = {**os.environ, 'PYTHONUTF8': '1', 'PYTHONIOENCODING': 'utf-8'}
    return subprocess.run(
        [
            sys.executable,
            str(ROOT / 'scripts' / 'conformance.py'),
            'api',
            '--url',
            url,
            '--include-path',
            '/health',
            '--max-examples',
            '5',
            '--seed',
            '1',
        ],
        capture_output=True,
        text=True,
        encoding='utf-8',
        check=False,
        env=env,
    )


@pytest.mark.skipif(shutil.which('st') is None, reason='needs schemathesis on PATH')
def test_api_harness_passes_a_conforming_server() -> None:
    for url in serve({'status': 'ok'}):
        result = run_api(url)
        assert result.returncode == 0, result.stdout[-3000:]


@pytest.mark.skipif(shutil.which('st') is None, reason='needs schemathesis on PATH')
def test_api_harness_fails_a_wrong_response() -> None:
    for url in serve({'status': 'broken'}):
        result = run_api(url)
        # 1 is "the API failed a check"; anything else would be the tool failing
        assert result.returncode == 1, result.stdout[-3000:]
        assert 'schema' in result.stdout.lower()


def recorded(phase: str, cases: dict[str, str], answered: list[str]) -> str:
    """One NDJSON report line: a scenario of `cases` (id to path), those `answered` by name."""
    recorder: dict[str, object] = {
        'cases': {i: {'value': {'method': 'POST', 'path': path}} for i, path in cases.items()},
        'interactions': {i: {} for i in answered},
        'checks': {},
    }
    return json.dumps({'ScenarioFinished': {'phase': phase, 'recorder': recorder}})


def test_only_an_unsent_stateful_case_is_an_expected_error(tmp_path: Path) -> None:
    report = tmp_path / 'events.ndjson'
    cases = {'ok': '/zones', 'unsent': '/auth/requests', 'hung': '/auth/requests'}
    lines = [
        recorded('stateful', cases, ['ok']),
        recorded('fuzzing', {'other': '/clients'}, []),
    ]
    report.write_text('\n'.join(lines), encoding='utf-8')
    errored = conformance.errored_cases(report, {'ok', 'hung'})
    assert [(phase, expected) for phase, _, expected in errored] == [
        ('stateful', True),  # never sent
        ('stateful', False),  # sent, no response
        ('fuzzing', False),  # never sent, but no other phase records before it sends
    ]
    assert len(conformance.unexpected_errors(errored)) == 2
    # A hook that noted nothing answered can't show that anything was unsent
    assert not any(expected for *_, expected in conformance.errored_cases(report, set()))


@pytest.mark.skipif(shutil.which('st') is None, reason='needs schemathesis on PATH')
def test_the_hooks_note_each_case_sent(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    sent = tmp_path / 'sent.txt'
    monkeypatch.setenv(conformance.SENT_LOG_ENV, str(sent))
    monkeypatch.setenv('SCHEMATHESIS_HOOKS', str(conformance.SCHEMATHESIS_HOOKS))
    for url in serve({'status': 'ok'}):
        # Without run_api, which names a log of its own
        report = tmp_path / 'events.ndjson'
        cmd = ['st', 'run', str(conformance.OPENAPI), '--url', url, '--include-path', '/health']
        cmd += ['--max-examples', '2', '--report', 'ndjson', '--report-ndjson-path', str(report)]
        subprocess.run(cmd, capture_output=True, check=False, env={**os.environ, 'PYTHONUTF8': '1'})
        answered: set[str] = set()
        for line in report.read_text(encoding='utf-8').splitlines():
            event: dict[str, Any] = json.loads(line).get('ScenarioFinished') or {}
            answered.update(event.get('recorder', {}).get('interactions', {}))
        assert answered
        assert answered & set(sent.read_text().split())


def test_path_parameters_a_client_would_rewrite_are_left_out() -> None:
    # `/zones/./deactivate` goes out as `/zones/deactivate`, and `..` climbs a level
    # `/zones//test` goes out as `/zones/test`
    for rewritten in ('', '.', '..'):
        assert not schemathesis_hooks.reaches_the_node({'id': rewritten})
        assert not schemathesis_hooks.reaches_the_node({'id': 'z1', 'action': rewritten})
    for kept in ('...', '.a', 'a.', 'z1', '%2E', ' . '):
        assert schemathesis_hooks.reaches_the_node({'id': kept})
    assert schemathesis_hooks.reaches_the_node(None)
    assert schemathesis_hooks.reaches_the_node({})


@pytest.mark.skipif(shutil.which('st') is None, reason='needs schemathesis on PATH')
def test_a_linked_id_a_client_would_rewrite_is_not_sent(tmp_path: Path) -> None:
    # As schemathesis infers for specs/openapi.yaml: linked by the id of the request
    link = {'operationId': 'testZone', 'parameters': {'path.id': '$request.body#/id'}}
    text = {'type': 'string'}
    sent_zone = {
        'type': 'object',
        'required': ['id'],
        'properties': {'id': {'enum': ['', '.', '..', 'z1']}},
    }
    zone_id = {'name': 'id', 'in': 'path', 'required': True, 'schema': text}
    spec = {
        'openapi': '3.1.0',
        'info': {'title': 'Zones', 'version': '1'},
        'paths': {
            '/zones': {
                'post': {
                    'requestBody': {
                        'required': True,
                        'content': {'application/json': {'schema': sent_zone}},
                    },
                    'responses': {'201': {'description': 'Added.', 'links': {'Test': link}}},
                }
            },
            '/zones/{id}/test': {
                'parameters': [zone_id],
                'post': {
                    'operationId': 'testZone',
                    'responses': {'200': {'description': 'Started.'}},
                },
            },
        },
    }
    paths: set[str] = set()

    class Recorder(Stub):
        def do_POST(self) -> None:
            self.rfile.read(int(self.headers.get('Content-Length') or 0))
            paths.add(self.path)
            self.reply(201 if self.path == '/zones' else 200, {'id': 'new'})

    server = ThreadingHTTPServer(('127.0.0.1', 0), Recorder)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        url = f'http://127.0.0.1:{server.server_address[1]}'
        cmd = ['st', 'run', str(write(tmp_path, 'openapi.json', spec)), '--url', url]
        cmd += ['--phases', 'stateful', '--mode', 'positive', '--max-examples', '50', '--seed', '1']
        hooks = str(conformance.SCHEMATHESIS_HOOKS)
        env = {**os.environ, 'PYTHONUTF8': '1', 'SCHEMATHESIS_HOOKS': hooks}
        subprocess.run(cmd, capture_output=True, check=False, env=env)
    finally:
        server.shutdown()
        server.server_close()
    assert '/zones/z1/test' in paths  # the link was followed
    assert not paths & {'/zones/test', '/zones//test', '/test'}


def test_the_harness_node_reaches_simulated_devices_only(monkeypatch: pytest.MonkeyPatch) -> None:
    started: list[list[str]] = []
    environments: list[dict[str, str]] = []

    class Node:
        def __init__(self, cmd: list[str], env: dict[str, str], **_: object) -> None:
            started.append(cmd)
            environments.append(env)

        def terminate(self) -> None:
            pass

        def wait(self, timeout: float | None = None) -> int:
            return 0

    def healthy(_: str) -> bool:
        return True

    monkeypatch.setattr(conformance.subprocess, 'Popen', Node)
    monkeypatch.setattr(conformance, '_healthy', healthy)
    monkeypatch.setenv('FOLO_DATA_DIR', 'a-real-folder')
    with conformance.own_node(Path('folo')):
        pass
    [cmd] = started
    assert cmd[1:3] == ['run', '--demo']
    assert '--home' not in cmd
    [env] = environments
    assert not any(name.upper().startswith('FOLO_') for name in env)


def test_the_harness_leaves_discovery_out() -> None:
    config = tomllib.loads(conformance.SCHEMATHESIS_CONFIG.read_text(encoding='utf-8'))
    off = [o for o in config['operations'] if not o.get('enabled', True)]
    assert any('discoverProviders' in o['include-operation-id'] for o in off)
