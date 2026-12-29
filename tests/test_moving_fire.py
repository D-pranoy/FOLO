"""The fire mode, against docs/specs/effects/mode-fire.md."""

from __future__ import annotations

import numpy as np
import pytest

from folo_source.effects.moving.common import Look
from folo_source.effects.moving.fire import Fire

WHITE = np.full((1, 3), 255.0)


def fire(length: int = 200, seed: int = 1) -> Fire:
    return Fire(length, np.random.default_rng(seed))


def first_frames(v: float, floor: float = 0.0, count: int = 3000) -> np.ndarray:
    """The heat of the spark cells after one frame, for many generators."""
    look = Look(WHITE, floor=floor, speed=0)
    modes = [fire(seed=seed) for seed in range(count)]
    for mode in modes:
        mode.frame(0, v, 0.01, look)
    return np.array([mode._heat[:13] for mode in modes])  # pyright: ignore[reportPrivateUsage]


@pytest.mark.parametrize(('v', 'floor', 'level'), [(0, 0, 0), (1, 0, 1), (0, 0.5, 0.5)])
def test_sparks(v: float, floor: float, level: float) -> None:
    heat = first_frames(v, floor)
    assert not heat[:, 12].any()  # 12 spark cells of 200
    lit = heat[heat[:, 0] > 0][:, :12]
    assert len(lit) / len(heat) == pytest.approx(0.3 + 0.5 * level, abs=0.03)
    scale = 0.55 + 0.45 * level
    assert lit.min() >= scale * 0.6 * 0.85 and lit.max() <= scale
    assert lit.mean() == pytest.approx(scale * 0.8 * 0.925, rel=0.02)
    assert (lit.max(axis=1) / lit.min(axis=1)).max() <= 1 / 0.85  # one burst for all of them


def test_the_reference_range_of_the_first_spark() -> None:
    look = Look(WHITE, speed=0)
    shown = [fire(seed=seed).frame(0, 0.0, 0.01, look)[:12, 0] for seed in range(200)]
    sparked = np.array([row for row in shown if row.any()])
    # 1.8 x the least heat, 0.55 x 0.6 x 0.85
    assert sparked.min() >= 255 * 0.504
    assert sparked.max() <= 255


class NoSparks:
    """A generator whose draws never make a spark."""

    def random(self) -> float:
        return 1.0


def still(length: int, heat: np.ndarray) -> Fire:
    mode = fire(length)
    mode.rng = NoSparks()  # pyright: ignore[reportAttributeAccessIssue]
    mode._heat = heat.astype(float)  # pyright: ignore[reportPrivateUsage]
    return mode


def test_heat_spreads_to_its_neighbours() -> None:
    mode = still(200, np.repeat([0.4, 0.0], [12, 188]))
    mode.frame(0, 0.0, 0.01, Look(WHITE, speed=0))
    heat = mode._heat  # pyright: ignore[reportPrivateUsage]
    assert heat[11] == pytest.approx(0.3, rel=0.002)
    assert heat[12] == pytest.approx(0.1, rel=0.002)
    assert heat[13] == 0


def test_heat_rises_by_whole_cells_and_leaves_zero_behind() -> None:
    heat = np.zeros(200)
    heat[50] = 1.0
    mode, look = still(200, heat), Look(WHITE, speed=50)
    mode.frame(0, 1.0, 0.01, look)
    assert np.argmax(mode._heat) == 50  # pyright: ignore[reportPrivateUsage]
    mode.frame(0, 1.0, 0.01, look)
    assert np.argmax(mode._heat) == 51  # pyright: ignore[reportPrivateUsage]


def test_cooling_follows_the_formula() -> None:
    length, dt = 200, 0.02
    mode = still(length, np.ones(length))
    mode.frame(0, 0.25, dt, Look(WHITE, speed=0))
    u = np.arange(length) / length
    waves = np.cos(2 * np.pi * 4.744 * u + 4 * np.pi * dt)
    waves -= np.cos(2 * np.pi * 13.44 * u - 1.2 * np.pi * dt)
    expected = np.exp(-(7 + 2.45 * waves) * dt / (length * 2.0))
    assert mode._heat == pytest.approx(expected)  # pyright: ignore[reportPrivateUsage]


def test_drawing() -> None:
    palette = np.array([[0.0, 0, 0], [255.0, 0, 0]])
    mode = still(3, np.array([0.2, 0.2, 0.2]))
    frame = mode.frame(0, 0.0, 0.0, Look(palette, speed=0))
    assert frame[:, 0] == pytest.approx([255 * 0.2 * 0.36] * 3)
