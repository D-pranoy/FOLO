"""
Deterministic synthetic audio for the golden tests (RB-01 step 6).

The instruments and song() are in folo_source/inputs/synth.py, which the
demo player streams too; the signals only the tests need are here.
"""

from __future__ import annotations

import math
from collections.abc import Callable, Iterator

import numpy as np

from folo_source.inputs.synth import (
    CHORDS,
    PACKET,
    RATE,
    Capture,
    Floats,
    Song,
    capture,
    hat,
    kick,
    place,
    song,
    stereo,
    time_axis,
    tone,
    white_noise,
)

__all__ = ['PACKET', 'RATE', 'Capture', 'Song', 'capture', 'song', 'tone']


def pcm16(frames: Capture) -> bytes:
    """The 16-bit samples behind captured frames, to fingerprint a signal."""
    return np.round(frames.astype(np.float64) * 32768.0).astype('<i2').tobytes()


def packets(frames: Capture) -> Iterator[Capture]:
    """480-frame packets; a shorter last one is dropped."""
    for start in range(0, len(frames) - PACKET + 1, PACKET):
        yield frames[start : start + PACKET]


def _pink(rng: np.random.Generator, n: int) -> Floats:
    """Pink noise (1/f power) with an RMS of 1."""
    spectrum = np.fft.rfft(white_noise(rng, n))
    f = np.fft.rfftfreq(n, 1.0 / RATE)
    scale = np.zeros_like(f)
    scale[f >= 10.0] = 1.0 / np.sqrt(f[f >= 10.0])
    pink = np.fft.irfft(spectrum * scale, n)
    return pink / np.sqrt(np.mean(pink**2))


# ---------------------------------------------------------------- instruments


def piano_note(freq: float, seconds: float, gain: float) -> Floats:
    """A struck note: a few harmonics, the upper ones dying sooner."""
    return sum(
        (tone(freq * h, seconds, gain / h, 0.9 / h, attack=0.002) for h in (1, 2, 3, 4)),
        np.zeros(round(seconds * RATE)),
    )


def pad(freqs: tuple[float, ...], seconds: float, gain: float) -> Floats:
    """A slow chord with soft attack and release."""
    t = time_axis(seconds)
    shape = np.minimum(1.0, np.minimum(t / 1.5, (seconds - t) / 1.5))
    chord = sum((np.sin(2.0 * np.pi * f * t + i) for i, f in enumerate(freqs)), np.zeros_like(t))
    return gain * chord * np.clip(shape, 0.0, 1.0)


# ---------------------------------------------------------------- renderer signals


def sweep(seconds: float = 3.0, lo: float = 20.0, hi: float = 20000.0, gain: float = 0.5) -> Floats:
    """A log sine sweep on both channels."""
    t = time_axis(seconds)
    k = math.log(hi / lo)
    phase = 2.0 * math.pi * lo * seconds / k * (np.exp(t / seconds * k) - 1.0)
    fade = np.clip(np.minimum(t, seconds - t) / 0.05, 0.0, 1.0)
    return stereo(gain * np.sin(phase) * fade)


def kicks(seconds: float = 3.0, bpm: float = 120.0, seed: int = 1) -> Floats:
    """Kicks on the beat and hats in between."""
    rng = np.random.default_rng(seed)
    out = np.zeros((round(seconds * RATE), 2))
    beat = 60.0 / bpm
    for i in range(int(seconds / beat) + 1):
        place(out, i * beat, kick())
        place(out, i * beat + beat / 2.0, hat(rng))
    return out


def pink_bursts(seconds: float = 3.0, seed: int = 2) -> Floats:
    """Pink noise stepping through -40, -20 and -8 dBFS, with +12 dB bursts."""
    rng = np.random.default_rng(seed)
    n = round(seconds * RATE)
    noise = _pink(rng, n)
    t = np.arange(n) / RATE
    level = np.where(t < seconds / 3, 0.01, np.where(t < 2 * seconds / 3, 0.1, 0.4))
    bursts = np.where((t % 0.6) < 0.15, 4.0, 1.0)
    return stereo(np.clip(noise * level * bursts * 0.3, -1.0, 1.0))


def silence(seconds: float = 1.0) -> Floats:
    return np.zeros((round(seconds * RATE), 2))


def antiphase(seconds: float = 2.0) -> Floats:
    """Tones with the right channel inverted: a mono mix would cancel them."""
    t = time_axis(seconds)
    x = (
        0.3 * np.sin(2.0 * np.pi * 100.0 * t)
        + 0.2 * np.sin(2.0 * np.pi * 1000.0 * t)
        + 0.1 * np.sin(2.0 * np.pi * 5000.0 * t)
    ) * (0.5 + 0.5 * np.sin(2.0 * np.pi * 2.0 * t))
    return np.column_stack((x, -x))


def medley(gain: float = 1.0) -> Floats:
    """Sweep, kicks, pink noise bursts, silence and out-of-phase stereo: 8 s."""
    parts = (sweep(2.0), kicks(2.0), pink_bursts(2.0), silence(0.5), antiphase(1.5))
    return np.concatenate(parts) * gain


# ---------------------------------------------------------------- songs


def pads(seconds: float = 20.0, seed: int = 4, noise_db: float | None = -50.0) -> Capture:
    """
    Slow chords that overlap and change at uneven times: no beat. A pink
    noise floor `noise_db` below the peak stands in for a recording's; None
    leaves the sines perfectly clean, which the beat tracker locks onto (a
    known defect, see docs/architecture/current-system.md).
    """
    rng = np.random.default_rng(seed)
    out = np.zeros((round(seconds * RATE), 2))
    at = 0.0
    while at < seconds:
        length = 3.0 + 4.0 * float(rng.random())
        chord = CHORDS[int(rng.random() * 4)]
        place(out, at, pad(chord, length, 0.12))
        at += 1.3 + 2.9 * float(rng.random())
    out *= 0.6 / float(np.max(np.abs(out)))
    if noise_db is not None:
        out += stereo(_pink(rng, len(out)) * 0.6 * 10.0 ** (noise_db / 20.0))
    return capture(out)


def two_tones(seconds: float = 20.0) -> Capture:
    """A steady, perfectly clean fifth (220 and 330 Hz): the tracker locks onto it."""
    t = time_axis(seconds)
    x = 0.2 * np.sin(2.0 * np.pi * 220.0 * t) + 0.2 * np.sin(2.0 * np.pi * 329.63 * t)
    return capture(stereo(x))


def piano(seconds: float = 20.0, seed: int = 5) -> Capture:
    """Random notes at random times (about 3 a second): no beat."""
    rng = np.random.default_rng(seed)
    out = np.zeros((round(seconds * RATE), 2))
    at = 0.2
    while at < seconds:
        semitone = int(rng.random() * 36)
        place(out, at, piano_note(110.0 * 2.0 ** (semitone / 12.0), 1.5, 0.25))
        # exponential gaps, mean 1/3 s
        at += -math.log(1.0 - float(rng.random())) / 3.0 + 0.02
    return capture(out * (0.6 / float(np.max(np.abs(out)))))


def speech(seconds: float = 20.0, seed: int = 6) -> Capture:
    """Bursts of voice-band noise at syllable rate with pauses: no beat."""
    rng = np.random.default_rng(seed)
    n = round(seconds * RATE)
    noise = _pink(rng, n)
    voiced = np.zeros(n)
    t = np.arange(n) / RATE
    at = 0.3
    while at < seconds:
        syllables = 2 + int(rng.random() * 6)
        for _ in range(syllables):
            length = 0.08 + 0.2 * float(rng.random())
            start, stop = round(at * RATE), min(n, round((at + length) * RATE))
            if start >= n:
                break
            k = np.arange(stop - start) / max(1, stop - start - 1)
            voiced[start:stop] = np.sin(np.pi * k) * (0.5 + 0.5 * float(rng.random()))
            at += length + 0.03 + 0.12 * float(rng.random())
        at += 0.3 + 0.9 * float(rng.random())
    pitch = 0.3 * np.sin(2.0 * np.pi * 140.0 * t + 3.0 * np.sin(2.0 * np.pi * 0.7 * t))
    x = (noise * 0.15 + pitch) * voiced
    return capture(stereo(x * (0.6 / float(np.max(np.abs(x))))))


def gap() -> Floats:
    """
    Kicks, 2 s of silence, kicks, 1.5 s of silence: 6 s. Long enough for the
    ambient light to fade in part way, back out when the kicks return, and in again.
    """
    return np.concatenate((kicks(1.0), silence(2.0), kicks(1.5, seed=3), silence(1.5)))


# Signals by name: captured frames ready to be cut into packets
SIGNALS: dict[str, Callable[[], Capture]] = {
    'medley': lambda: capture(medley()),
    'medley_quiet': lambda: capture(medley(0.01)),  # -40 dB: auto level adds the most
    'gap': lambda: capture(gap()),  # silence in the middle: ambient fades in and out
    'song': lambda: song(120.0, 5).frames,  # 12.5 s: about 6 s of beats after the lock
}
