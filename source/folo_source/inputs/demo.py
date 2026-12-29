"""
The demo's inputs (docs/process/testing-policy.md#demo-mode): a player with
three synthetic songs, which the audio input "captures" and the media input
follows. No sound plays, and nothing of this computer's sound, apps or
players is read or controlled.

The songs are the same samples on every run, handed over in 480-frame
packets at real-time pace. A stall delays the music instead of dropping
some of it, so the analysis sees the same packets each time.
"""

from __future__ import annotations

import struct
import threading
import time
import zlib
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from typing import Any

import numpy as np
import numpy.typing as npt

from folo_source.inputs.audio.analyzer import channel_peaks
from folo_source.inputs.audio.common import GAP, RATE, WAIT_RETRY, CaptureBase, OnAudio
from folo_source.inputs.media.art import ART_PIXELS, cover_colors
from folo_source.inputs.synth import PACKET, Capture, song

OUTPUT = 'Demo speakers'
MICROPHONE = 'Demo microphone'
APP = 'Demo Player'
APP_EXE = 'demo-player.exe'
ARTIST = 'FOLO'
ALBUM = 'Demo Songs'
BARS = 24  # of each song: 41 to 63 seconds
TICK = 0.01  # seconds between looks at the clock
ART_SCALE = 4  # the cover is this many times ART_PIXELS wide

Rgb = tuple[int, int, int]


@dataclass(frozen=True)
class Track:
    title: str
    bpm: float
    style: str  # song()'s
    seed: int
    cover: tuple[Rgb, Rgb, Rgb]


TRACKS = (
    Track('Four on the Floor', 120.0, 'four', 11, ((230, 30, 90), (40, 80, 230), (250, 170, 30))),
    Track('Slow Rock', 92.0, 'rock', 12, ((240, 90, 20), (150, 30, 200), (250, 210, 60))),
    Track('Night Drive', 140.0, 'four', 13, ((20, 200, 190), (110, 40, 220), (240, 40, 160))),
)


def demo_sources() -> dict[str, Any]:
    """The demo's audio sources, in the shape of the capture's sources()."""
    return {
        'default': OUTPUT,
        'devices': [{'name': OUTPUT, 'output': True}, {'name': MICROPHONE, 'output': False}],
        'apps': [{'exe': APP_EXE, 'name': APP, 'active': True, 'peak': 0.7}],
    }


def cover_pixels(track: Track) -> npt.NDArray[np.uint8]:
    """The track's cover: diagonal bands of its colours, ART_PIXELS square."""
    y, x = np.indices((ART_PIXELS, ART_PIXELS))
    bands = (x + y) * 6 // (2 * ART_PIXELS) % len(track.cover)
    return np.array(track.cover, dtype=np.uint8)[bands]


def png(pixels: npt.NDArray[np.uint8]) -> bytes:
    """rows x cols x rgb as a PNG file."""
    rows, cols, _ = pixels.shape

    def chunk(kind: bytes, data: bytes) -> bytes:
        checksum = zlib.crc32(kind + data)
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', checksum)

    lines = b''.join(b'\0' + row.tobytes() for row in pixels)  # filter 0 on every line
    header = struct.pack('>IIBBBBB', cols, rows, 8, 2, 0, 0, 0)
    return (
        b'\x89PNG\r\n\x1a\n'
        + chunk(b'IHDR', header)
        + chunk(b'IDAT', zlib.compress(lines))
        + chunk(b'IEND', b'')
    )


class DemoPlayer:
    """Plays the songs one after another, over and over. Any thread may call it."""

    def __init__(self, bars: int = BARS) -> None:
        self.bars = bars  # of each song
        self._lock = threading.Lock()
        self._songs: dict[int, Capture] = {}
        self._index = 0
        self._position = 0  # in frames, of the song
        self._playing = True
        self._changes = 1  # songs started, the first included

    @property
    def index(self) -> int:
        """Which of TRACKS is on."""
        return self._index

    @property
    def playing(self) -> bool:
        return self._playing

    @property
    def changes(self) -> int:
        return self._changes

    def packet(self) -> Capture | None:
        """The next PACKET frames, going on to the next song after one; None while paused."""
        with self._lock:
            if not self._playing:
                return None
            frames = self._song(self._index)
            if self._position + PACKET > len(frames):
                self._go(1)
                frames = self._song(self._index)
            start = self._position
            self._position += PACKET
            return frames[start : start + PACKET]

    def control(self, action: object) -> bool:
        """play_pause, next or previous. True if it was one of them."""
        with self._lock:
            if action == 'play_pause':
                self._playing = not self._playing
            elif action in ('next', 'previous'):
                self._go(1 if action == 'next' else -1)
            else:
                return False
            return True

    def _go(self, step: int) -> None:
        self._index = (self._index + step) % len(TRACKS)
        self._position = 0
        self._changes += 1

    def _song(self, index: int) -> Capture:
        """The song's frames, made when it first plays."""
        if index not in self._songs:
            track = TRACKS[index]
            self._songs[index] = song(track.bpm, self.bars, track.style, track.seed).frames
        return self._songs[index]


class DemoCapture(CaptureBase):
    """
    "Captures" the player. Every source demo_sources() lists hears the same
    music. While the player is paused no audio comes, as from an output's
    loopback. A source the demo doesn't have is waited for.
    """

    def __init__(
        self, player: DemoPlayer, settings: Callable[[], Mapping[str, Any]], on_audio: OnAudio
    ) -> None:
        super().__init__(settings, on_audio)
        self.player = player

    def _open(self, wanted: tuple[Any, Any, Any]) -> bool:
        """Sets what the UI shows of the source; False when the demo doesn't have it."""
        device, app, mode = wanted
        if app and mode == 'except':
            self.label, self.kind = f'Everything except {app}', 'except'
        elif app:
            self.label, self.kind = APP if app.lower() == APP_EXE else app, 'only'
            return app.lower() == APP_EXE
        elif device in ('default', OUTPUT):
            self.label, self.kind = OUTPUT, 'output'
        else:
            self.label, self.kind = str(device).removeprefix('in:'), 'input'
            return device == f'in:{MICROPHONE}'
        return True

    def _loop(self) -> None:
        while self.running:
            wanted = self._wanted()
            if self._open(wanted):
                self.format = (RATE, 2, True)
                self._set_state('ok')
                self._stream(wanted)
            else:
                self._set_state('waiting', f"The demo has no source called '{self.label}'")
                self._sleep(WAIT_RETRY, wanted)

    def _stream(self, wanted: tuple[Any, Any, Any]) -> None:
        """Hands over the packets as they fall due, until the source changes."""
        step = PACKET / RATE
        due = time.perf_counter()
        fresh = True
        while self.running and self._wanted() == wanted:
            now = time.perf_counter()
            if now - due > GAP:
                due = now  # stalled: go on from here rather than catch up
            while due <= now and self.running:
                frames = self.player.packet()
                if frames is None:
                    fresh, due = True, now + step
                    self.packets = 0.0
                    break
                peaks = np.asarray(channel_peaks(frames), dtype=np.float32)
                self._update_meter(peaks, now)
                self.packets = RATE / PACKET
                self.on_audio(frames, peaks, fresh)
                fresh = False
                due += step
            time.sleep(TICK)


class DemoNowPlaying:
    """The player as a media session, with the interface of the platforms' NowPlaying."""

    thread: threading.Thread | None = None  # it needs none
    message = ''

    def __init__(self, enabled: Callable[[], bool], player: DemoPlayer) -> None:
        self.enabled = enabled
        self.player = player
        self._art = [
            (
                png(cover_pixels(track).repeat(ART_SCALE, axis=0).repeat(ART_SCALE, axis=1)),
                'image/png',
            )
            for track in TRACKS
        ]
        self._colors = [tuple(cover_colors(cover_pixels(track))) for track in TRACKS]

    def start(self) -> None:
        pass

    def stop(self) -> None:
        pass

    @property
    def state(self) -> str:
        if not self.enabled():
            return 'off'
        return 'playing' if self.player.playing else 'paused'

    @property
    def paused(self) -> bool:
        return self.state == 'paused'

    @property
    def track(self) -> int:
        return self.player.changes

    @property
    def app(self) -> str:
        return APP if self.enabled() else ''

    @property
    def title(self) -> str:
        return TRACKS[self.player.index].title if self.enabled() else ''

    @property
    def artist(self) -> str:
        return ARTIST if self.enabled() else ''

    @property
    def album(self) -> str:
        return ALBUM if self.enabled() else ''

    @property
    def art(self) -> tuple[bytes, str] | None:
        return self._art[self.player.index] if self.enabled() else None

    @property
    def art_id(self) -> int:
        """The same for the same cover on every run."""
        return self.player.index + 1

    @property
    def colors(self) -> tuple[str, ...]:
        return self._colors[self.player.index] if self.enabled() else ()

    def control(self, action: object) -> bool:
        return self.enabled() and self.player.control(action)
