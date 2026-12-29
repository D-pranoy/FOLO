"""
The demo's inputs (docs/process/testing-policy.md#demo-mode): the same music
on every run, a player that answers its controls, and an engine that never
touches this computer's sound or players.
"""

from __future__ import annotations

import io
import os
import subprocess
import sys
import threading
import time
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

import numpy as np
import pytest

from folo_source import cli
from folo_source.contracts import models
from folo_source.inputs import demo
from folo_source.inputs.audio.input import AudioInput, AudioPacket
from folo_source.inputs.listing import list_inputs
from folo_source.inputs.media.input import MediaInput
from folo_source.publish import frames, link
from folo_source.runtime.source import NOT_AVAILABLE, SourceEngine
from tests import beat_fixtures, synth
from tests.fake_node import FakeNode
from tests.test_inputs import audio_settings
from tests.test_source_engine import config_apply

TOKEN = 'd' * 43
ROOT = Path(__file__).resolve().parent.parent


def wait_until(check: Callable[[], bool], timeout: float = 10.0) -> None:
    end = time.monotonic() + timeout
    while not check():
        assert time.monotonic() < end, 'timed out'
        time.sleep(0.01)


def test_the_player_plays_the_same_packets_every_time_and_loops() -> None:
    first, again = demo.DemoPlayer(bars=1), demo.DemoPlayer(bars=1)
    seen: set[int] = set()
    count = 0
    while first.changes <= len(demo.TRACKS):  # until the first song comes back
        a, b = first.packet(), again.packet()
        assert a is not None and b is not None
        assert a.shape == (synth.PACKET, 2)
        assert np.array_equal(a, b)
        seen.add(first.index)
        count += 1
    assert seen == {0, 1, 2}
    assert first.index == 0
    assert count * synth.PACKET / synth.RATE > 10  # seconds of music


@pytest.mark.parametrize('track', demo.TRACKS, ids=lambda track: track.title)
def test_the_beat_tracker_follows_every_song(track: demo.Track) -> None:
    result = beat_fixtures.run(
        beat_fixtures.Fixture(
            track.title, lambda: synth.song(track.bpm, 8, track.style, track.seed)
        )
    )
    score = beat_fixtures.score(result)
    assert score.locked_at is not None and score.locked_at < 12.0
    assert score.beats_off == []
    assert score.beats_missed == []


def test_controls() -> None:
    player = demo.DemoPlayer()
    media = MediaInput(lambda: True, audio_settings, player)
    assert media.available and media.health() == 'ok'
    before = media.status()
    models.MediaState.model_validate(before)
    assert before['state'] == 'playing' and before['title'] == demo.TRACKS[0].title
    assert media.control('next')
    after = media.status()
    assert after['title'] == demo.TRACKS[1].title
    assert after['art'] != before['art'] and after['colors'] != before['colors']
    assert media.track == 2
    assert media.control('previous') and media.status() == before
    assert media.control('play_pause')
    assert media.paused and player.packet() is None
    assert media.control('play_pause')
    assert not media.paused and player.packet() is not None
    assert not media.control('louder')


def test_covers_are_images_with_colours() -> None:
    media = MediaInput(lambda: True, audio_settings, demo.DemoPlayer())
    for _ in demo.TRACKS:
        assert media.art is not None
        data, content_type = media.art
        assert content_type == 'image/png' and data.startswith(b'\x89PNG\r\n\x1a\n')
        assert len(media.colors) >= 2
        media.control('next')
    if sys.platform == 'linux':  # Pillow is a dependency there
        from PIL import Image  # pyright: ignore[reportMissingImports]

        image = Image.open(io.BytesIO(data))
        image.load()
        assert image.size == (demo.ART_PIXELS * demo.ART_SCALE,) * 2


def test_media_that_is_off_shows_nothing() -> None:
    media = MediaInput(lambda: False, audio_settings, demo.DemoPlayer())
    status = media.status()
    assert status['state'] == 'off' and status['title'] == '' and status['art'] == 0
    assert not media.control('next')


def test_the_capture_follows_the_player_and_the_chosen_source() -> None:
    player = demo.DemoPlayer()
    settings = audio_settings()
    packets: list[AudioPacket] = []
    audio = AudioInput(
        lambda: settings,
        packets.append,
        lambda wanted, on_audio: demo.DemoCapture(player, wanted, on_audio),
    )
    audio.start()
    try:
        wait_until(lambda: len(packets) > 20)
        status = audio.status()
        models.InputStatus.model_validate(status)
        assert status['state'] == 'ok' and status['label'] == demo.OUTPUT
        player.control('play_pause')
        time.sleep(0.1)
        count = len(packets)
        time.sleep(0.2)
        assert len(packets) == count  # as an output's loopback in silence
        player.control('play_pause')
        wait_until(lambda: len(packets) > count)
        settings['device'] = 'in:Someone else'
        wait_until(lambda: audio.health() == 'waiting')
        settings.update(device='default', app=demo.APP_EXE)
        wait_until(lambda: audio.health() == 'ok')
        assert audio.status()['label'] == demo.APP
    finally:
        audio.stop()
        assert audio.thread is not None
        audio.thread.join(3.0)
    assert not audio.thread.is_alive()


def test_the_listing_names_only_demo_sources() -> None:
    listing = list_inputs(True, demo.demo_sources)
    models.InputList.model_validate(listing)
    assert listing['outputs'] == [{'name': demo.OUTPUT}]
    assert [app['exe'] for app in listing['apps']] == [demo.APP_EXE]


@pytest.fixture
def node() -> Iterator[FakeNode]:
    node = FakeNode(TOKEN).start()
    yield node
    node.stop()


def test_the_engine_in_demo_mode(node: FakeNode, monkeypatch: pytest.MonkeyPatch) -> None:
    """Music, beat, now playing and controls over the link, and none of the real inputs."""

    def refuse(*args: Any, **kwargs: Any) -> Any:
        raise AssertionError('the demo reached for this computer')

    for name in (
        'folo_source.inputs.audio.input.Capture',
        'folo_source.inputs.audio.capture.sources',
        'folo_source.inputs.media.windows.NowPlaying',
        'folo_source.inputs.media.linux.NowPlaying',
    ):
        monkeypatch.setattr(name, refuse)
    ended: list[str] = []
    engine = SourceEngine(node.url, TOKEN, ended.append, seed=1, demo=True)
    engine.start()
    try:
        assert engine.link.wait_connected(5.0)
        assert node.request('config.apply', config_apply(), 1)['result'] == {}
        node.wait_for(lambda: [n for n in node.notifications('activity') if n['params']['active']])
        playing = node.wait_for(lambda: node.notifications('media'))[-1]['params']
        assert playing['title'] == demo.TRACKS[0].title
        art = node.request('media.art', {'art_id': playing['art']}, 2)['result']
        assert art['content_type'] == 'image/png'
        listing = node.request('inputs.list', {}, 3)['result']
        assert listing['default_output'] == demo.OUTPUT

        def locked() -> bool:
            signals = [frames.decode_signal_frame(f) for f in node.received(link.TYPE_SIGNAL)]
            return any(f.index == 0 and f.values[2] == 1.0 for f in signals[-20:])

        wait_until(locked, 20.0)
        assert node.request('media.control', {'action': 'next'}, 4)['result'] == {}
        node.wait_for(
            lambda: node.notifications('media')[-1]['params']['title'] == demo.TRACKS[1].title
        )
        assert node.request('media.art', {'art_id': playing['art']}, 5)['error']['code'] == (
            NOT_AVAILABLE
        )
        assert node.request('media.control', {'action': 'play_pause'}, 6)['result'] == {}
        node.wait_for(lambda: node.notifications('activity')[-1]['params']['quiet_s'] > 0.3)
        status = node.notifications('status')[-1]['params']
        assert status['inputs']['audio'] == 'ok' and status['errors'] == []
    finally:
        engine.stop()
    assert ended == []


def test_the_command_takes_demo(node: FakeNode) -> None:
    assert not cli.parser().parse_args([]).demo
    env = dict(os.environ, FOLO_SOURCE_LINK=node.url, FOLO_SOURCE_TOKEN=TOKEN)
    process = subprocess.Popen(
        [sys.executable, '-m', 'folo_source', '--demo', '--seed', '1'],
        cwd=ROOT,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    try:
        node.wait_for(lambda: node.notifications('status'), timeout=20.0)
        listing = node.request('inputs.list', {}, 1)['result']
        assert listing['default_output'] == demo.OUTPUT
        node.request('restart', {'component': 'engine'}, 2)
        assert process.wait(10.0) == 0
    finally:
        if process.poll() is None:
            process.kill()
        process.communicate()


def test_stopping_the_capture_is_quick() -> None:
    capture = demo.DemoCapture(demo.DemoPlayer(), audio_settings, lambda frames, peaks, fresh: None)
    capture.start()
    threading.Event().wait(0.05)
    capture.stop()
    assert capture.thread is not None
    capture.thread.join(3.0)
    assert not capture.thread.is_alive()


def test_a_hung_player_stops_neither_the_frames_nor_the_heartbeat(
    node: FakeNode, monkeypatch: pytest.MonkeyPatch
) -> None:
    """The controller goes dark after 0.5 s without a frame, and restarts the engine after 5 s."""
    engine = SourceEngine(node.url, TOKEN, lambda reason: None, seed=1, demo=True)
    answers = threading.Event()

    def hung(action: str) -> bool:
        return answers.wait(20.0)

    monkeypatch.setattr(engine.media, 'control', hung)
    engine.start()
    try:
        assert engine.link.wait_connected(5.0)
        assert node.request('config.apply', config_apply(), 1)['result'] == {}
        node.wait_for(lambda: len(node.received(link.TYPE_SURFACE)) > 10)
        node.send_request('media.control', {'action': 'play_pause'}, 2)
        gaps: list[float] = []
        count, last = len(node.received(link.TYPE_SURFACE)), time.monotonic()
        beats = len(node.notifications('status'))
        end = last + 2.0
        while time.monotonic() < end:
            now_count = len(node.received(link.TYPE_SURFACE))
            if now_count != count:
                gaps.append(time.monotonic() - last)
                count, last = now_count, time.monotonic()
            time.sleep(0.005)
        gaps.append(time.monotonic() - last)
        assert max(gaps) < 0.4
        assert len(node.notifications('status')) > beats
        # and other requests are answered meanwhile
        assert 'result' in node.request('inputs.list', {}, 3)
        assert node.request('config.apply', config_apply(), 4)['result'] == {}
        assert node.answer(2) is None
        answers.set()
        assert node.wait_for(lambda: node.answer(2))['result'] == {}
    finally:
        answers.set()
        engine.stop()
