"""The scroll mode, against docs/specs/effects/mode-scroll.md."""

from __future__ import annotations

import numpy as np
import pytest

from folo_source.effects.moving.common import Look
from folo_source.effects.moving.scroll import Scroll

WHITE = np.full((1, 3), 255.0)


def scroll(length: int = 40) -> Scroll:
    return Scroll(length, np.random.default_rng(1))


def test_reference_values() -> None:
    mode, look = scroll(), Look(WHITE, speed=100, width=100)
    peaks: list[int] = []
    for i in range(5):
        frame = mode.frame(0, 1.0 if i == 0 else 0.0, 0.01, look)[:, 0]
        assert np.flatnonzero(frame).tolist() == [i]
        peaks.append(int(frame[i]))
    assert peaks == [255, 236, 219, 203, 188]


def test_speed_0_holds_the_largest_value_in_the_first_cell() -> None:
    mode, look = scroll(), Look(WHITE, speed=0, width=100)
    first = mode.frame(0, 1.0, 0.01, look)
    second = mode.frame(0, 0.5, 0.01, look)
    assert first[0, 0] == 255
    assert second[0, 0] == pytest.approx(255 * np.exp(-3 * 0.01 / 40))
    assert not second[1:].any()


def test_every_vacated_cell_gets_the_color_at_full_strength() -> None:
    frame = scroll().frame(0, 1.0, 0.05, Look(WHITE, speed=100))
    assert np.flatnonzero(frame[:, 0] == 255).tolist() == [0, 1, 2, 3, 4]
    assert (scroll().frame(0, 1.0, 1.0, Look(WHITE, speed=2000)) == 255).all()


def test_the_fraction_of_a_cell_is_kept() -> None:
    mode, look = scroll(), Look(WHITE, speed=50)
    lit = [np.count_nonzero(mode.frame(0, 1.0, 0.01, look)[:, 0]) for _ in range(6)]
    assert lit == [1, 2, 2, 3, 3, 4]


def test_the_backdrop_is_the_larger_value() -> None:
    frame = scroll().frame(0, 0.0, 0.01, Look(WHITE, floor=0.2))
    assert frame == pytest.approx(np.full((40, 3), 51.0))
