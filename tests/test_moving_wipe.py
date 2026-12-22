"""The wipe mode, against docs/specs/effects/mode-wipe.md."""

from __future__ import annotations

import numpy as np
import pytest

from folo_source.effects.moving.common import Look
from folo_source.effects.moving.wipe import Wipe

RGB = np.array([[255.0, 0, 0], [0, 255.0, 0], [0, 0, 255.0]])
RED, GREEN, BLUE = RGB


def wipe(length: int = 100) -> Wipe:
    return Wipe(length, np.random.default_rng(1))


def test_reference_values() -> None:
    mode, look = wipe(), Look(RGB, speed=100, width=100)
    covered: list[int] = []
    for i in range(10):
        frame = mode.frame(float(i == 0), 1.0, 0.1, look)
        green = round(frame[:, 1].sum() / 255)
        covered.append(green)
        assert frame[100 - green :] == pytest.approx(np.tile(GREEN, (green, 1)), abs=1e-6)
        assert frame[: 100 - green] == pytest.approx(np.tile(RED, (100 - green, 1)), abs=1e-6)
    assert covered[:3] == [19, 36, 51]
    assert covered[-1] == 100


def test_a_sweep_runs_from_the_first_frame() -> None:
    frame = wipe().frame(0, 1.0, 0.1, Look(RGB, speed=100, width=100))
    assert frame[:19] == pytest.approx(np.tile(RED, (19, 1)), abs=1e-6)
    assert frame[19:] == pytest.approx(np.tile(BLUE, (81, 1)), abs=1e-6)


def test_a_smaller_size_is_a_bar_that_rests_at_the_end() -> None:
    mode, look = wipe(), Look(RGB, speed=100, width=30)
    entering = mode.frame(1.0, 1.0, 0.1, look)
    assert np.flatnonzero(entering[:, 1]).tolist() == list(range(81, 100))
    for _ in range(20):
        mode.frame(0, 1.0, 0.1, look)
    resting = mode.frame(0, 1.0, 0.1, look)
    assert resting[:30] == pytest.approx(np.tile(GREEN, (30, 1)))
    assert not resting[30:].any()


def test_speed_0_shows_the_previous_color_or_no_bar() -> None:
    whole = wipe().frame(1.0, 1.0, 0.1, Look(RGB, speed=0, width=100))
    assert whole == pytest.approx(np.tile(RED, (100, 1)))
    assert not wipe().frame(1.0, 1.0, 0.1, Look(RGB, speed=0, width=99)).any()


def test_the_level_and_the_glow_scale_it() -> None:
    frame = wipe().frame(0, 0.5, 1.0, Look(RGB, floor=0.2, speed=2000, width=100))
    assert frame == pytest.approx(np.tile(RED * 0.6, (100, 1)))
    assert not wipe().frame(0, 0.0, 1.0, Look(RGB, width=100)).any()
