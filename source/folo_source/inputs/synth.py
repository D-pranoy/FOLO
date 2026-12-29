"""
Synthetic music (RB-01 step 6): drums, bass and chords with known beat
times. The demo player (inputs/demo.py) streams it, and the golden tests
build their signals from it (tests/synth.py), so a change here changes the
goldens.

Everything is made in float64, quantized to 16 bits and handed over as the
float32 frames WASAPI delivers. The quantization absorbs the last-bit
differences of sin, exp and FFTs between platforms, so the same code gives
the same samples everywhere. Noise comes from Generator.random(), whose
stream numpy keeps stable.
"""

from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np
import numpy.typing as npt

RATE = 48000
PACKET = 480  # frames per packet, as the studio's capture delivers them

Floats = npt.NDArray[np.float64]
Capture = npt.NDArray[np.float32]


def capture(samples: Floats) -> Capture:
    """Quantizes frames x 2 in -1..1 to 16 bits and returns them as float32."""
    q = np.clip(np.round(samples * 32768.0), -32768.0, 32767.0)
    return (q / 32768.0).astype(np.float32)


def time_axis(seconds: float) -> Floats:
    return np.arange(round(seconds * RATE), dtype=np.float64) / RATE


def stereo(x: Floats) -> Floats:
    return np.column_stack((x, x))


def white_noise(rng: np.random.Generator, n: int) -> Floats:
    return rng.random(n) * 2.0 - 1.0


def envelope(n: int, decay: float) -> Floats:
    """An exponential decay over n samples, `decay` seconds to 1/e."""
    return np.exp(-np.arange(n, dtype=np.float64) / (decay * RATE))


def place(out: Floats, at: float, sound: Floats) -> None:
    """Adds a mono sound to frames x 2 at `at` seconds."""
    start = round(at * RATE)
    if start >= len(out):
        return
    end = min(len(out), start + len(sound))
    out[start:end] += sound[: end - start, None]


def kick(gain: float = 0.8) -> Floats:
    t = time_axis(0.4)
    freq = 50.0 + 70.0 * np.exp(-t / 0.03)
    phase = 2.0 * np.pi * np.cumsum(freq) / RATE
    return gain * np.sin(phase) * np.exp(-t / 0.25)


def snare(rng: np.random.Generator, gain: float = 0.45) -> Floats:
    t = time_axis(0.25)
    noise = white_noise(rng, len(t))
    noise[1:] -= noise[:-1] * 0.6  # brighter
    body = np.sin(2.0 * np.pi * 180.0 * t) * np.exp(-t / 0.08)
    return gain * (0.7 * noise * np.exp(-t / 0.12) + 0.5 * body)


def hat(rng: np.random.Generator, gain: float = 0.18) -> Floats:
    n = round(0.08 * RATE)
    noise = white_noise(rng, n + 1)
    return gain * (noise[1:] - noise[:-1]) * envelope(n, 0.025)


def tone(freq: float, seconds: float, gain: float, decay: float, attack: float = 0.005) -> Floats:
    t = time_axis(seconds)
    rise = np.minimum(1.0, t / attack) if attack > 0 else np.ones_like(t)
    return gain * np.sin(2.0 * np.pi * freq * t) * rise * np.exp(-t / decay)


def strum(freqs: tuple[float, ...], seconds: float, gain: float) -> Floats:
    """A chord struck at once and held, with a short release at the end."""
    t = time_axis(seconds)
    shape = np.clip(np.minimum(t / 0.01, (seconds - t) / 0.05), 0.0, 1.0) * np.exp(-t / 3.0)
    chord = sum((np.sin(2.0 * np.pi * f * t + i) for i, f in enumerate(freqs)), np.zeros_like(t))
    return gain * chord * shape


@dataclass
class Song:
    """A synthetic song and its true beats."""

    frames: Capture
    beats: list[float]  # seconds
    bars: list[float]  # first beats of the bars, seconds
    # Spans (seconds) without drums, where no beat can be heard
    breaks: list[tuple[float, float]] = field(default_factory=list[tuple[float, float]])


CHORDS = (
    (220.0, 277.18, 329.63),  # A
    (196.0, 246.94, 293.66),  # G
    (174.61, 220.0, 261.63),  # F
    (164.81, 207.65, 246.94),  # E
)
BASS = (55.0, 49.0, 43.65, 41.2)


def song(
    bpm: float,
    bars: int,
    style: str = 'four',
    seed: int = 3,
    end_bpm: float | None = None,
    breakdown: tuple[int, int] | None = None,
    swing: float = 0.0,
) -> Song:
    """
    Kick, snare, hats, a bass note per beat and a chord per bar. `style`:
    'four' (a kick on every beat) or 'rock' (kicks on 1 and 3, and the "and"
    of 3). `end_bpm` drifts the tempo linearly. `breakdown` (first bar, bar
    after the last) leaves the drums and bass out. `swing` delays every
    second eighth by that share of an eighth.
    """
    rng = np.random.default_rng(seed)
    count = bars * 4
    end = bpm if end_bpm is None else end_bpm
    beats: list[float] = []
    t = 1.0
    for i in range(count):
        beats.append(t)
        tempo = bpm + (end - bpm) * i / max(1, count - 1)
        t += 60.0 / tempo
    length = t + 1.5
    out = np.zeros((round(length * RATE), 2))
    breaks: list[tuple[float, float]] = []
    for i, at in enumerate(beats):
        bar, beat = divmod(i, 4)
        period = (beats[i + 1] if i + 1 < count else t) - at
        if beat == 0:
            place(out, at, strum(CHORDS[bar % 4], period * 4, 0.06))
        if breakdown is not None and breakdown[0] <= bar < breakdown[1]:
            if beat == 0 and bar == breakdown[0]:
                breaks.append((at, beats[min(count - 1, breakdown[1] * 4)]))
            continue
        # The bass restrikes the bar's note on every beat: only the bar start changes it
        place(out, at, tone(BASS[bar % 4], period, 0.35, 0.3))
        if style == 'four' or beat in (0, 2):
            place(out, at, kick())
        if style == 'rock' and beat == 2:
            place(out, at + period / 2.0, kick(0.6))
        if beat in (1, 3):
            place(out, at, snare(rng))
        place(out, at, hat(rng))
        place(out, at + period / 2.0 * (1.0 + swing), hat(rng, 0.12))
    peak = float(np.max(np.abs(out)))
    frames = capture(out * (0.7 / peak))
    return Song(frames, beats, beats[::4], breaks)
