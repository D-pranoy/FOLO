"""
The Windows media input's thread has an apartment of its own for as long as it
uses WinRT, on every way out, and the engine ends that thread before the audio's.
The media sessions are fakes: no player of this computer is asked anything, and
nothing is captured.
"""

from __future__ import annotations

import sys
import threading
import time
import weakref
from collections.abc import Callable
from typing import Any

import pytest

from folo_source.inputs.media import windows
from folo_source.runtime.source import SourceEngine

TIMEOUT = 15.0

Made = list['weakref.ref[Manager]']


class Manager:
    """A session manager without sessions, noting its events' registrations."""

    def __init__(self, calls: list[str]) -> None:
        self.calls = calls

    def add_current_session_changed(self, handler: Callable[..., None]) -> int:
        self.calls.append('add')
        return 1

    def add_sessions_changed(self, handler: Callable[..., None]) -> int:
        self.calls.append('add')
        return 2

    def remove_current_session_changed(self, token: int) -> None:
        self.calls.append('remove')

    def remove_sessions_changed(self, token: int) -> None:
        self.calls.append('remove')

    def get_sessions(self) -> list[Any]:
        self.calls.append('sessions')
        return []


def fake_winrt(
    monkeypatch: pytest.MonkeyPatch, request: Callable[[], Any], apartment: bool = True
) -> None:
    """WinRT's session manager as `request()` gives it; its apartments too with `apartment`."""

    class Operation:
        def get(self) -> Any:
            return request()

    class SessionManager:
        @staticmethod
        def request_async() -> Operation:
            return Operation()

    monkeypatch.setattr(windows, 'SessionManager', SessionManager)
    if apartment:

        class ApartmentType:
            MULTI_THREADED = 'MTA'

        monkeypatch.setattr(windows, 'ApartmentType', ApartmentType, raising=False)


def note_apartment(
    monkeypatch: pytest.MonkeyPatch, calls: list[str], made: Made, threads: set[int]
) -> None:
    def init(kind: str) -> None:
        threads.add(threading.get_ident())
        calls.append(f'init {kind}')

    def uninit() -> None:
        threads.add(threading.get_ident())
        alive = any(manager() is not None for manager in made)
        calls.append('uninit with a manager alive' if alive else 'uninit')

    monkeypatch.setattr(windows, 'init_apartment', init, raising=False)
    monkeypatch.setattr(windows, 'uninit_apartment', uninit, raising=False)


def run_until(playing: windows.NowPlaying, reached: Callable[[], bool]) -> None:
    """Starts the media thread, stops it once `reached()`, and waits for its end."""
    playing.start()
    thread = playing.thread
    assert thread is not None
    deadline = time.monotonic() + TIMEOUT
    while not reached() and thread.is_alive():
        assert time.monotonic() < deadline, 'timed out'
        time.sleep(0.01)
    playing.stop()
    thread.join(TIMEOUT)
    assert not thread.is_alive()


def audio() -> dict[str, Any]:
    return {'app': '', 'app_mode': 'only'}


def test_the_apartment_spans_everything_the_thread_does(monkeypatch: pytest.MonkeyPatch) -> None:
    calls: list[str] = []
    made: Made = []
    threads: set[int] = set()

    def request() -> Manager:
        calls.append('request')
        manager = Manager(calls)
        made.append(weakref.ref(manager))
        return manager

    fake_winrt(monkeypatch, request)
    note_apartment(monkeypatch, calls, made, threads)
    playing = windows.NowPlaying(lambda: True, audio)
    run_until(playing, lambda: playing.state == 'none')
    assert calls[:4] == ['init MTA', 'request', 'add', 'add']
    assert set(calls[4:-3]) == {'sessions'}
    assert calls[-3:] == ['remove', 'remove', 'uninit']
    assert playing.thread is not None
    assert threads == {playing.thread.ident}


def test_it_is_released_when_the_sessions_cannot_be_read(monkeypatch: pytest.MonkeyPatch) -> None:
    calls: list[str] = []

    def request() -> Manager:
        raise OSError('no media sessions here')

    fake_winrt(monkeypatch, request)
    note_apartment(monkeypatch, calls, [], set())
    playing = windows.NowPlaying(lambda: True, audio)
    run_until(playing, lambda: playing.state == 'error')
    assert playing.message == 'no media sessions here'
    assert calls == ['init MTA', 'uninit']


def test_it_is_released_when_the_thread_fails(monkeypatch: pytest.MonkeyPatch) -> None:
    calls: list[str] = []
    made: Made = []
    failures: list[threading.ExceptHookArgs] = []

    def request() -> Manager:
        manager = Manager(calls)
        made.append(weakref.ref(manager))
        return manager

    def enabled() -> bool:
        if made:
            raise RuntimeError('unexpected')
        return True

    monkeypatch.setattr(threading, 'excepthook', failures.append)
    fake_winrt(monkeypatch, request)
    note_apartment(monkeypatch, calls, made, set())
    playing = windows.NowPlaying(enabled, audio)
    run_until(playing, lambda: False)  # its next look, a second later, ends it
    assert [str(failure.exc_value) for failure in failures] == ['unexpected']
    assert calls[-3:] == ['remove', 'remove', 'uninit']


def test_no_apartment_is_released_that_was_not_taken(monkeypatch: pytest.MonkeyPatch) -> None:
    calls: list[str] = []

    def refuse(kind: str) -> None:
        raise OSError('changed mode')

    fake_winrt(monkeypatch, lambda: Manager(calls))
    note_apartment(monkeypatch, calls, [], set())
    monkeypatch.setattr(windows, 'init_apartment', refuse, raising=False)
    playing = windows.NowPlaying(lambda: True, audio)
    run_until(playing, lambda: playing.state == 'error')
    assert calls == []
    assert playing.message == 'Windows Runtime did not start: changed mode'


def test_a_refused_apartment_is_asked_for_again(monkeypatch: pytest.MonkeyPatch) -> None:
    calls: list[str] = []
    fake_winrt(monkeypatch, lambda: Manager(calls))
    note_apartment(monkeypatch, calls, [], set())
    granted: Callable[[str], None] = vars(windows)['init_apartment']  # untyped without winrt

    def refuse_once(kind: str) -> None:
        calls.append('refused')
        monkeypatch.setattr(windows, 'init_apartment', granted)
        raise OSError('not yet')

    monkeypatch.setattr(windows, 'init_apartment', refuse_once)
    playing = windows.NowPlaying(lambda: True, audio)
    run_until(playing, lambda: playing.state == 'none')
    assert calls[:2] == ['refused', 'init MTA']
    assert calls.count('uninit') == 1


def test_a_control_has_an_apartment_on_its_callers_thread(monkeypatch: pytest.MonkeyPatch) -> None:
    calls: list[str] = []

    class Session:
        def __getattr__(self, name: str) -> Callable[[], Any]:
            def ask() -> Any:
                calls.append(name)
                raise OSError('the player went away')

            return ask

    fake_winrt(monkeypatch, lambda: Manager(calls))
    note_apartment(monkeypatch, calls, [], set())
    playing = windows.NowPlaying(lambda: True, audio)
    assert not playing.control('next')
    assert calls == [], 'nothing to ask without a session'
    monkeypatch.setattr(playing, '_session', Session())
    assert not playing.control('next')
    assert calls == ['init MTA', 'try_skip_next_async', 'uninit']


@pytest.mark.skipif(sys.platform != 'win32', reason='needs Windows')
def test_the_real_apartment_does_not_depend_on_another_thread(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """With Windows' own apartments: the thread is in one, by itself, while it asks for sessions."""
    import ctypes

    ole32 = ctypes.WinDLL('ole32')
    seen: list[tuple[int, int, int]] = []

    def apartment() -> tuple[int, int, int]:
        """CoGetApartmentType: the result, the type (1 multithreaded) and qualifier (1 implicit)."""
        kind, qualifier = ctypes.c_int(-1), ctypes.c_int(-1)
        result = ole32.CoGetApartmentType(ctypes.byref(kind), ctypes.byref(qualifier))
        return result, kind.value, qualifier.value

    # As the capture's thread does: COM for a thread that then ends
    other = threading.Thread(target=lambda: ole32.CoInitializeEx(None, 0))

    def request() -> Manager:
        seen.append(apartment())
        other.start()
        other.join()
        seen.append(apartment())
        return Manager([])

    fake_winrt(monkeypatch, request, apartment=False)
    playing = windows.NowPlaying(lambda: True, audio)
    run_until(playing, lambda: playing.state != 'starting')
    assert playing.state == 'none', playing.message
    assert seen == [(0, 1, 0), (0, 1, 0)]


class Ending:
    """An input's thread that ends when `end` is set, and what stop() finds."""

    def __init__(self) -> None:
        self.end = threading.Event()
        self.thread = threading.Thread(target=self.end.wait, daemon=True)
        self.thread.start()


@pytest.fixture
def inputs(monkeypatch: pytest.MonkeyPatch) -> tuple[SourceEngine, Ending, Ending]:
    """An engine that was never started, with fake inputs whose threads are running."""
    engine = SourceEngine('ws://127.0.0.1:9', 'f' * 43, lambda reason: None, demo=True)
    media, sound = Ending(), Ending()
    monkeypatch.setattr(type(engine.media), 'thread', property(lambda _: media.thread))
    monkeypatch.setattr(type(engine.audio), 'thread', property(lambda _: sound.thread))
    return engine, media, sound


def test_the_media_thread_ends_before_the_audio_is_stopped(
    monkeypatch: pytest.MonkeyPatch, inputs: tuple[SourceEngine, Ending, Ending]
) -> None:
    engine, media, sound = inputs
    media_was_alive: list[bool] = []

    def stop_audio() -> None:
        media_was_alive.append(media.thread.is_alive())
        sound.end.set()

    monkeypatch.setattr(engine.media, 'stop', media.end.set)
    monkeypatch.setattr(engine.audio, 'stop', stop_audio)
    engine.stop(TIMEOUT)
    assert media_was_alive == [False]
    assert not sound.thread.is_alive()


def test_a_media_thread_that_hangs_does_not_keep_the_audio_running(
    monkeypatch: pytest.MonkeyPatch, inputs: tuple[SourceEngine, Ending, Ending]
) -> None:
    engine, media, sound = inputs
    monkeypatch.setattr(engine.media, 'stop', lambda: None)
    monkeypatch.setattr(engine.audio, 'stop', sound.end.set)
    began = time.monotonic()
    engine.stop(0.4)
    assert time.monotonic() - began < TIMEOUT / 2, 'stop() kept to its own limit'
    assert media.thread.is_alive()
    sound.thread.join(TIMEOUT)
    assert not sound.thread.is_alive()
    media.end.set()
    media.thread.join(TIMEOUT)
