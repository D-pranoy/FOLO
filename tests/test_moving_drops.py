"""The hits and the drops mode, against modes-common.md and mode-drops.md in docs/specs/effects/."""

from __future__ import annotations

import math

import numpy as np
import pytest

from folo_source.effects.moving.common import Look
from folo_source.effects.moving.drops import Drops
from folo_source.effects.moving.hits import Hits

WHITE = np.full((1, 3), 255.0)


def hits(levels: list[float], dt: float = 0.02) -> list[int]:
    """The frames that are hits."""
    detector = Hits()
    return [i for i, x in enumerate(levels) if detector.step(x, dt)]


def test_a_hit_needs_half_and_arms_again_below_a_quarter() -> None:
    assert hits([0.49, 0.5, 1, 1]) == [1]
    assert hits([1, 0, 0, 0.3, 1]) == [0, 4]
    assert hits([1, 0.25, 0.25, 0.25, 1]) == [0]


def test_hits_are_60_ms_apart() -> None:
    assert hits([1, 0, 1, 1]) == [0, 3]
    assert hits([1, 0, 1, 1, 1, 1, 1], dt=0.01) == [0, 6]


def drops(length: int = 40) -> Drops:
    return Drops(length, np.random.default_rng(1))


def test_reference_values() -> None:
    mode, look = drops(201), Look(WHITE, speed=0, release=0, width=100)
    peaks = [mode.frame(1.0 if i == 0 else 0.0, 0, 0.01, look).max() for i in range(9)]
    # the center lies between two cells: up to half a cell off the peak of a ripple 100.5 wide
    expected = [255 * math.exp(-0.5 * (i + 1)) for i in range(7)]
    assert peaks[:7] == pytest.approx(expected, rel=0.006)
    assert peaks[7:] == [0, 0]


def test_the_strength_is_the_target_of_the_hit() -> None:
    def peak(x: float, v: float) -> float:
        return drops().frame(x, v, 0.01, Look(WHITE, speed=0)).max()

    assert peak(0.5, 1.0) == pytest.approx(peak(1.0, 0.0) / 2)


def test_a_ripple_spreads_both_ways_and_leaves_the_line() -> None:
    mode, look = drops(101), Look(WHITE, speed=100, width=3, release=5000)
    mode.frame(1.0, 0, 0.0, look)
    middle = float(np.argmax(mode.frame(0, 0, 0.0, look)[:, 0]))
    frame = mode.frame(0, 0, 0.1, look)[:, 0]
    lit = np.flatnonzero(frame > 0)
    assert set(np.abs(lit - middle).round()) <= {8, 9, 10, 11, 12}
    for _ in range(12):
        frame = mode.frame(0, 0, 0.1, look)
    assert not frame.any()


def test_at_most_32_ripples() -> None:
    mode, look = drops(), Look(WHITE, speed=0, release=5000)
    for i in range(80):
        mode.frame(float(i % 2 == 0), 0, 0.06, look)
    assert len(mode._ripples) == 32  # pyright: ignore[reportPrivateUsage]


def test_places_and_colors_cover_their_ranges() -> None:
    mode, look = drops(40), Look(WHITE, speed=0, release=0)
    found: list[tuple[float, float]] = []
    for i in range(4000):
        mode.frame(float(i % 2 == 0), 0, 0.06, look)
        if i % 2 == 0:
            ripple = mode._ripples[-1]  # pyright: ignore[reportPrivateUsage]
            found.append((ripple.center / 39, ripple.shade))
    values = np.array(found)
    assert values.min() >= 0 and values.max() <= 1
    assert values.mean(axis=0) == pytest.approx([0.5, 0.5], abs=0.03)
    assert values.std(axis=0) == pytest.approx([12**-0.5] * 2, abs=0.02)
    assert abs(np.corrcoef(values.T)[0, 1]) < 0.08


def test_no_hits_leave_the_backdrop() -> None:
    assert drops().frame(0, 1.0, 0.01, Look(WHITE, floor=0.2)) == pytest.approx(51)
