"""
The `folo-source` command stops cleanly (RB-03 steps 3 and 4), against a fake
node: on SIGINT and SIGTERM, and on Windows on Ctrl+C, Ctrl+Break and when its
console is closed. It stops its threads in time, tells the node, logs "stopped"
as JSON lines and exits with status 0; also when the stop, or the node's
`restart`, is sent straight after `config.apply`, so that it comes while the
inputs start or just after (which of the two isn't forced).

Everything here runs with `--demo`: synthetic music and a synthetic player, so
no test captures this computer's sound or looks at its media sessions. That also
means the platforms' own capture and media code isn't covered here.

On Windows the engine gets a hidden console of its own, and a helper process
attaches to it to send the event, so the test needs no console itself.
"""

from __future__ import annotations

import json
import os
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Generator, Iterator
from contextlib import contextmanager
from datetime import datetime
from pathlib import Path
from typing import Any

import pytest

from folo_source.publish import link
from folo_source.runtime import lifecycle
from folo_source.runtime.source import SourceEngine
from tests.fake_node import FakeNode
from tests.test_source_engine import config_apply

TOKEN = 'e' * 43
ROOT = Path(__file__).resolve().parent.parent
# How long the test waits, which says nothing about the engine: a busy machine needs it
START_TIMEOUT = 180.0
STOP_TIMEOUT = 120.0
# The engine's own limit is checked in its log, from the stop request to "stopped"
STOP_MARGIN = 5.0  # seconds beyond JOIN_TIMEOUT for everything that isn't a wait
CONTROL_C_EXIT = 0xC000013A  # how Windows ends a process whose console was closed

# Attaches to the console of the process given, says so, and sends the event once
# it is told to on stdin: 'ctrl-c' or 'break' (to everything attached; the helper
# ignores Ctrl+C itself) or 'close' (closes the console window)
HELPER = r"""
import ctypes, sys
kernel32 = ctypes.WinDLL('kernel32', use_last_error=True)
user32 = ctypes.WinDLL('user32', use_last_error=True)
kernel32.GetConsoleWindow.restype = ctypes.c_void_p
user32.PostMessageW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_ssize_t]
pid, event = int(sys.argv[1]), sys.argv[2]
kernel32.FreeConsole()
if not kernel32.AttachConsole(pid):
    sys.exit(f'AttachConsole failed: {ctypes.get_last_error()}')
if event != 'close':
    kernel32.SetConsoleCtrlHandler(None, True)
hwnd = kernel32.GetConsoleWindow()
print('ready', flush=True)
sys.stdin.readline()
if event in ('ctrl-c', 'break'):
    if not kernel32.GenerateConsoleCtrlEvent(0 if event == 'ctrl-c' else 1, 0):
        sys.exit(f'GenerateConsoleCtrlEvent failed: {ctypes.get_last_error()}')
else:
    kernel32.FreeConsole()
    if not hwnd or not user32.PostMessageW(hwnd, 0x0010, 0, 0):
        sys.exit(f'closing the console failed: {ctypes.get_last_error()}')
"""

STOPS = ['ctrl-c', 'break', 'close'] if sys.platform == 'win32' else ['sigint', 'sigterm']
# What the engine logs as the reason of each
REASONS = {
    'ctrl-c': 'SIGINT',
    'break': 'SIGBREAK',
    'close': 'the console was closed',
    'sigint': 'SIGINT',
    'sigterm': 'SIGTERM',
}


@pytest.fixture
def node() -> Iterator[FakeNode]:
    node = FakeNode(TOKEN, patience=START_TIMEOUT).start()
    yield node
    node.stop()


def machine_is_busy() -> bool:
    """Whether a thread that only counts gets less than most of a processor right now."""
    began, worked = time.perf_counter(), time.thread_time()
    while time.perf_counter() - began < 0.5:
        pass
    return time.thread_time() - worked < 0.4


def apply_params() -> dict[str, Any]:
    """The contract's `config.apply` example, on the demo's default output."""
    return {**config_apply(), 'inputs': {}}


class Engine:
    """A `folo-source --demo` process of this checkout, linked to `node`, and its log."""

    def __init__(self, node: FakeNode, log: Path) -> None:
        self.node = node
        self.log = log
        self.helper: subprocess.Popen[bytes] | None = None  # Stop's, on Windows
        command = [sys.executable, '-m', 'folo_source', '--demo', '--seed', '1']
        env = dict(os.environ, **{link.ENV_URL: node.url, link.ENV_TOKEN: TOKEN})
        # This checkout's engine, also when the venv has another one installed
        paths = [str(ROOT / 'source'), env.get('PYTHONPATH', '')]
        env['PYTHONPATH'] = os.pathsep.join(p for p in paths if p)
        creationflags, startup = 0, None
        if sys.platform == 'win32':
            # A venv's python.exe only launches the real one: start that directly, as
            # multiprocessing does, so the exit status is the engine's own
            base = str(getattr(sys, '_base_executable', sys.executable))
            if base != sys.executable:
                command[0] = base
                env['__PYVENV_LAUNCHER__'] = sys.executable
            startup = subprocess.STARTUPINFO()
            startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
            startup.wShowWindow = 0  # SW_HIDE
            creationflags = subprocess.CREATE_NEW_CONSOLE
        with log.open('wb') as out:
            self.process = subprocess.Popen(
                command,
                cwd=ROOT,
                env=env,
                stdout=out,
                stderr=subprocess.STDOUT,
                creationflags=creationflags,
                startupinfo=startup,
            )

    def text(self) -> str:
        return self.log.read_text(encoding='utf-8', errors='replace')

    def wait_linked(self) -> None:
        def status() -> bool:
            assert self.process.poll() is None, self.text()
            return bool(self.node.notifications('status'))

        self.node.wait_for(status, timeout=START_TIMEOUT)

    def wait_playing(self) -> None:
        """Until the configuration is applied, frames of it came and the demo's music is heard."""
        assert self.node.request('config.apply', apply_params(), 1).get('result') == {}
        self.node.wait_for(
            lambda: (
                self.node.received(link.TYPE_SURFACE)
                and any(n['params']['active'] for n in self.node.notifications('activity'))
            ),
            timeout=START_TIMEOUT,
        )

    def check_stopped(self, reason: str) -> int:
        """
        Waits for the end, checks what the engine logged, and returns its exit status.
        That a thread took longer than it may is a failure, unless this machine is too
        busy to tell slow from hung: test_every_thread_ends_when_it_gets_the_time does.
        """
        code = self.process.wait(timeout=STOP_TIMEOUT)
        busy = machine_is_busy()
        entries: list[dict[str, Any]] = []
        for line in self.text().splitlines():
            try:
                entries.append(json.loads(line))
            except ValueError:
                pytest.fail(f'not a JSON line: {line!r}\n{self.text()}')
        messages = [entry['msg'] for entry in entries]
        assert [m for m in messages if m.startswith('stopping: ')] == [f'stopping: {reason}']
        if messages[-1] != 'stopped':
            # Windows ends a process 5 s after its console was closed, done or not
            assert busy and code == CONTROL_C_EXIT, (code, messages)
            return code
        began, ended = (
            datetime.fromisoformat(next(e['ts'] for e in entries if e['msg'].startswith(start)))
            for start in ('stopping: ', 'stopped')
        )
        took = (ended - began).total_seconds()
        assert took < lifecycle.JOIN_TIMEOUT + STOP_MARGIN or busy, f'stopped in {took:.1f} s'
        assert not [e for e in entries if e['level'] in ('error', 'critical')], entries
        # lifecycle.join() says so when a thread takes longer than it may
        assert busy or not [m for m in messages if m.startswith('still running')], messages
        return code


@contextmanager
def running(node: FakeNode, log: Path) -> Generator[Engine]:
    engine = Engine(node, log)
    try:
        engine.wait_linked()
        yield engine
    finally:
        for process in (engine.process, engine.helper):
            if process is not None and process.poll() is None:
                process.kill()
                process.wait(timeout=30)


class Stop:
    """One way to stop the engine, ready to go: `send()` takes no time to speak of."""

    def __init__(self, engine: Engine, kind: str) -> None:
        self.engine = engine
        self.kind = kind
        self.reason = REASONS[kind]
        self.helper: subprocess.Popen[bytes] | None = None
        if sys.platform == 'win32':
            self.helper = engine.helper = subprocess.Popen(
                [sys.executable, '-c', HELPER, str(engine.process.pid), kind],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
            assert self.helper.stdout is not None
            if self.helper.stdout.readline().strip() != b'ready':
                pytest.fail(f'the helper did not attach: {self.helper.communicate()[1]!r}')

    def send(self) -> None:
        if self.helper is None:
            stop = signal.SIGINT if self.kind == 'sigint' else signal.SIGTERM
            self.engine.process.send_signal(stop)
            return
        assert self.helper.stdin is not None
        self.helper.stdin.write(b'\n')
        self.helper.stdin.flush()

    def check(self) -> None:
        """The engine stopped as it should, for this reason."""
        try:
            code = self.engine.check_stopped(self.reason)
        finally:
            if self.helper is not None:
                errors = self.helper.communicate(timeout=30)[1]
                # Ctrl+Break reaches the helper too, so only a failure it reports counts
                assert b'failed' not in errors, errors
        # Windows may end the process itself once its console's handler returns
        allowed = (0, CONTROL_C_EXIT) if self.kind == 'close' else (0,)
        assert code in allowed, f'exit status {code:#x}'


@pytest.mark.parametrize('kind', STOPS)
def test_it_stops_cleanly_while_playing(node: FakeNode, tmp_path: Path, kind: str) -> None:
    with running(node, tmp_path / 'engine.log') as engine:
        stop = Stop(engine, kind)
        engine.wait_playing()
        stop.send()
        stop.check()
        assert node.notifications('status')[-1]['params']['state'] == 'stopping'


@pytest.mark.parametrize('kind', STOPS)
def test_it_stops_cleanly_when_config_apply_was_just_sent(
    node: FakeNode, tmp_path: Path, kind: str
) -> None:
    with running(node, tmp_path / 'engine.log') as engine:
        stop = Stop(engine, kind)
        node.send_request('config.apply', apply_params(), 1)  # and no waiting for the answer
        stop.send()
        stop.check()


def test_a_restart_right_after_config_apply_ends_cleanly(node: FakeNode, tmp_path: Path) -> None:
    """The order of a crash seen once on a Windows runner without a sound device."""
    with running(node, tmp_path / 'engine.log') as engine:
        node.send_request('config.apply', apply_params(), 1)
        node.send_request('restart', {'component': 'engine'}, 2)
        assert engine.check_stopped('the link ended: restart') == 0
        for rid in (1, 2):
            assert node.wait_for(lambda rid=rid: node.answer(rid)).get('result') == {}


@pytest.mark.parametrize('playing', [True, False], ids=['playing', 'just applied'])
def test_every_thread_ends_when_it_gets_the_time(node: FakeNode, playing: bool) -> None:
    """The engine the command runs, with a limit no slow machine reaches: nothing hangs."""
    engine = SourceEngine(node.url, TOKEN, lambda reason: None, seed=1, demo=True)
    engine.start()
    try:
        assert engine.link.wait_connected(START_TIMEOUT)
        assert node.request('config.apply', apply_params(), 1)['result'] == {}
        if playing:
            node.wait_for(
                lambda: any(n['params']['active'] for n in node.notifications('activity')),
                timeout=START_TIMEOUT,
            )
    finally:
        engine.stop(STOP_TIMEOUT)
    for thread in (engine.thread, engine.link.thread, engine.audio.thread):
        assert thread is not None and not thread.is_alive()


def test_no_input_outlives_a_stop_during_config_apply(
    node: FakeNode, monkeypatch: pytest.MonkeyPatch
) -> None:
    """
    A stop that overtakes `config.apply` before it starts the inputs: the threads are
    held in that order, which once left the audio thread running.
    """
    engine = SourceEngine(node.url, TOKEN, lambda reason: None, seed=1, demo=True)
    applying, stopped = threading.Event(), threading.Event()
    apply, media_stop = engine.executor.apply, engine.media.stop

    def slow_apply(params: dict[str, Any]) -> None:
        apply(params)
        applying.set()
        stopped.wait(STOP_TIMEOUT)

    def last_stop() -> None:  # stop() has stopped the audio by now
        media_stop()
        stopped.set()

    monkeypatch.setattr(engine.executor, 'apply', slow_apply)
    monkeypatch.setattr(engine.media, 'stop', last_stop)
    engine.start()
    try:
        assert engine.link.wait_connected(START_TIMEOUT)
        node.send_request('config.apply', apply_params(), 1)
        assert applying.wait(START_TIMEOUT)
        engine.stop(STOP_TIMEOUT)
        assert engine.link.thread is not None and not engine.link.thread.is_alive()
        assert engine.audio.thread is None, 'the audio started after the stop had begun'
        assert engine.state == 'stopping'
    finally:
        engine.audio.stop()
        if engine.audio.thread is not None:
            engine.audio.thread.join(STOP_TIMEOUT)


class FakeInput:
    """An input whose start() says it was called, waits to be let through, then runs a thread."""

    def __init__(self) -> None:
        self.calls: list[str] = []
        self.starting, self.may_start = threading.Event(), threading.Event()
        self.ended = threading.Event()
        self.thread: threading.Thread | None = None

    def start(self) -> None:
        self.calls.append('start')
        self.starting.set()
        assert self.may_start.wait(STOP_TIMEOUT)
        self.thread = threading.Thread(target=self.ended.wait, daemon=True)
        self.thread.start()
        self.calls.append('started')

    def stop(self) -> None:
        self.calls.append('stop')
        self.ended.set()


@pytest.fixture
def held(
    node: FakeNode, monkeypatch: pytest.MonkeyPatch
) -> Iterator[tuple[SourceEngine, FakeInput, list[str]]]:
    """An engine whose `config.apply` is inside the audio input's start(), and the media's calls."""
    engine = SourceEngine(node.url, TOKEN, lambda reason: None, seed=1, demo=True)
    audio, media = FakeInput(), list[str]()
    monkeypatch.setattr(engine.audio, 'start', audio.start)
    monkeypatch.setattr(engine.audio, 'stop', audio.stop)
    monkeypatch.setattr(type(engine.audio), 'thread', property(lambda _: audio.thread))
    monkeypatch.setattr(engine.media, 'start', lambda: media.append('start'))
    monkeypatch.setattr(engine.media, 'stop', lambda: media.append('stop'))
    engine.start()
    try:
        assert engine.link.wait_connected(START_TIMEOUT)
        node.send_request('config.apply', apply_params(), 1)
        assert audio.starting.wait(START_TIMEOUT)
        yield engine, audio, media
    finally:
        audio.may_start.set()
        engine.stop(STOP_TIMEOUT)


def test_a_stop_waits_for_the_input_that_is_starting(
    node: FakeNode, held: tuple[SourceEngine, FakeInput, list[str]]
) -> None:
    engine, audio, media = held
    stopper = threading.Thread(target=engine.stop, args=(STOP_TIMEOUT,), daemon=True)
    stopper.start()
    stopping = engine._stopping  # pyright: ignore[reportPrivateUsage]
    assert stopping.wait(STOP_TIMEOUT)
    # Whatever the threads do now, stop() can't have stopped the audio: its start() isn't through
    assert audio.calls == ['start']
    assert stopper.is_alive()
    audio.may_start.set()
    stopper.join(STOP_TIMEOUT)
    assert not stopper.is_alive()
    assert audio.calls[:3] == ['start', 'started', 'stop']
    assert 'start' not in media, 'an input started after the stop had begun'
    for thread in (engine.thread, engine.link.thread, audio.thread):
        assert thread is not None and not thread.is_alive()
    assert engine.state == 'stopping'
    answer = node.wait_for(lambda: node.answer(1))
    assert answer['error']['message'] == 'the engine is stopping'


def test_a_start_that_hangs_does_not_hold_up_the_stop(
    held: tuple[SourceEngine, FakeInput, list[str]],
) -> None:
    engine, audio, media = held
    began = time.monotonic()
    engine.stop(0.2)
    assert time.monotonic() - began < STOP_TIMEOUT / 2, 'stop() kept to its own limit'
    assert 'started' not in audio.calls
    audio.may_start.set()
    link_thread = engine.link.thread
    assert link_thread is not None
    link_thread.join(STOP_TIMEOUT)
    assert not link_thread.is_alive()
    # The late start is undone by the thread that made it
    assert audio.calls[-2:] == ['started', 'stop']
    assert audio.thread is not None
    audio.thread.join(STOP_TIMEOUT)
    assert not audio.thread.is_alive()
    assert 'start' not in media
