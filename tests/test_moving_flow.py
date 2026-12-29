"""The flow mode, against docs/specs/effects/mode-flow.md."""

from __future__ import annotations

import numpy as np
import pytest

from folo_source.effects.moving.common import Look
from folo_source.effects.moving.flow import Flow

WHITE = np.full((1, 3), 255.0)


def flow(length: int = 40) -> Flow:
    return Flow(length, np.random.default_rng(1))


def test_reference_values() -> None:
    frame = flow().frame(0, 1.0, 0.01, Look(WHITE, speed=0, width=20))
    assert frame[:7, 0].astype(int).tolist() == [107, 143, 146, 108, 54, 18, 8]


def test_the_level_pushes_it_faster() -> None:
    look = Look(WHITE, floor=1.0, speed=10, width=20)
    loud = flow().frame(0, 1.0, 0.04, look)
    quiet = flow().frame(0, 0.0, 0.3, look)  # 0.4 of the speed instead of 3 times
    assert loud == pytest.approx(quiet)


def test_level_0_is_black_or_drifts_at_the_glow() -> None:
    mode = flow()
    assert not mode.frame(0, 0.0, 0.1, Look(WHITE)).any()
    look = Look(WHITE, floor=0.2)
    first = mode.frame(0, 0.0, 0.1, look)
    assert 0 < first.max() <= 51
    assert np.abs(mode.frame(0, 0.0, 0.1, look) - first).max() > 1


def test_the_color_position_folds_back() -> None:
    # A palette whose red is the position: it never jumps from 1 to 0
    palette = np.array([[0.0, 255, 0], [255.0, 255, 0]])
    mode, look = flow(400), Look(palette, speed=2000, width=100)
    for _ in range(30):
        frame = mode.frame(0, 1.0, 0.05, look)
        place = frame[:, 0] / np.maximum(frame[:, 1], 1e-9)
        assert np.abs(np.diff(place[frame[:, 1] > 1])).max() < 0.05
