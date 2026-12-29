"""The scan mode, against docs/specs/effects/mode-scan.md."""

from __future__ import annotations

import numpy as np
import pytest

from folo_source.effects.moving.common import Look
from folo_source.effects.moving.scan import Scan

WHITE = np.full((1, 3), 255.0)


def scan(length: int = 20) -> Scan:
    return Scan(length, np.random.default_rng(1))


def test_reference_values() -> None:
    mode, look = scan(), Look(WHITE, speed=20, width=20)
    for start in (2, 4, 6):
        frame = mode.frame(0, 1.0, 0.1, look)[:, 0]
        assert np.flatnonzero(frame == 255).tolist() == list(range(start, start + 4))
        assert np.count_nonzero(frame) == 4
    assert int(scan().frame(0, 1.0, 0.1, Look(WHITE, speed=3, width=33))[0, 0]) == 158


def test_it_bounces_and_drops_the_rest_of_the_distance() -> None:
    mode, look = scan(), Look(WHITE, speed=100, width=20)
    starts = [int(np.flatnonzero(mode.frame(0, 1.0, 0.1, look)[:, 0])[0]) for _ in range(6)]
    assert starts == [10, 16, 6, 0, 10, 16]


def test_level_0_stands_still_black_or_at_the_glow() -> None:
    mode = scan()
    assert not mode.frame(0, 0.0, 0.1, Look(WHITE)).any()
    glowing = mode.frame(0, 0.0, 0.1, Look(WHITE, floor=0.2))[:, 0]
    assert glowing[:4] == pytest.approx(51)
    assert not glowing[4:].any()


def test_the_whole_line_does_not_move() -> None:
    mode, look = scan(), Look(WHITE, width=100)
    first = mode.frame(0, 1.0, 0.1, look)
    assert mode.frame(0, 1.0, 0.1, look) == pytest.approx(first)


def test_the_eye_has_the_palette_color_of_its_middle() -> None:
    palette = np.array([[255.0, 0, 0], [0, 0, 255.0]])
    frame = scan().frame(0, 1.0, 0.1, Look(palette, speed=20, width=20))
    assert frame[3] == pytest.approx([255 * 0.8, 0, 255 * 0.2])
