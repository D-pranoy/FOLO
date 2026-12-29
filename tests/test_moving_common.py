"""What the moving modes share, against docs/specs/effects/modes-common.md."""

from __future__ import annotations

import numpy as np
import pytest

from folo_source.effects.moving import MODES, Look, MovingLayer
from folo_source.effects.moving.common import line_length, line_steps

RGB = np.array([[255.0, 0, 0], [0, 255.0, 0], [0, 0, 255.0]])


@pytest.mark.parametrize(
    ('direction', 'cells', 'steps'),
    [
        ('forward', 5, [0, 1, 2, 3, 4]),
        ('reverse', 5, [4, 3, 2, 1, 0]),
        ('center', 5, [2, 1, 0, 1, 2]),
        ('center', 6, [2, 1, 0, 0, 1, 2]),
        ('edges', 5, [0, 1, 2, 1, 0]),
        ('edges', 6, [0, 1, 2, 2, 1, 0]),
        ('center', 1, [0]),
        ('edges', 1, [0]),
    ],
)
def test_directions_place_the_steps(direction: str, cells: int, steps: list[int]) -> None:
    assert line_steps(direction, cells).tolist() == steps
    assert line_length(direction, cells) == max(steps) + 1


def test_palette_interpolates_between_evenly_spaced_colors() -> None:
    look = Look(RGB)
    assert look.color(0.0).tolist() == [255, 0, 0]
    assert look.color(0.25).tolist() == [127.5, 127.5, 0]
    assert look.color(0.5).tolist() == [0, 255, 0]
    assert look.color(1.0).tolist() == [0, 0, 255]
    assert Look(RGB[:1]).color(0.7).tolist() == [255, 0, 0]


def test_glow() -> None:
    look = Look(RGB, floor=0.2)
    assert look.lifted(0.0) == pytest.approx(0.2)
    assert look.lifted(0.5) == pytest.approx(0.6)
    assert look.backdrop(3) == pytest.approx(RGB * 0.2)
    assert look.backdrop(1) == pytest.approx(RGB[:1] * 0.2)


@pytest.mark.parametrize('mode', sorted(MODES))
@pytest.mark.parametrize('cells', [0, 1, 2, 3, 40])
@pytest.mark.parametrize('direction', ['forward', 'reverse', 'center', 'edges'])
def test_every_mode_stays_in_range_at_any_length(mode: str, cells: int, direction: str) -> None:
    for speed, width, floor in [(0, 1, 0.0), (120, 20, 0.3), (2000, 100, 1.0)]:
        layer = MovingLayer(mode, np.random.default_rng(1))
        look = Look(RGB, floor=floor, speed=speed, width=width)
        for i in range(60):
            level = 1.0 if i % 12 < 3 else 0.0
            frame = layer.frame(level, level, 0.02, look, direction, cells)
            assert frame.shape == (cells, 3)
            assert np.isfinite(frame).all()
            assert (frame >= 0).all() and (frame <= 255 + 1e-9).all()


@pytest.mark.parametrize('mode', sorted(MODES))
def test_state_starts_over_only_when_the_length_of_the_line_changes(mode: str) -> None:
    def run(cells: list[tuple[str, int]]) -> np.ndarray:
        layer = MovingLayer(mode, np.random.default_rng(1))
        look = Look(RGB, speed=30, release=2000)
        out = np.zeros((0, 3))
        for i, (direction, count) in enumerate(cells):
            out = layer.frame(1.0 if i == 0 else 0.4, 0.8, 0.05, look, direction, count)
        return out

    kept = run([('forward', 20)] * 4)
    turned = run([('forward', 20)] * 3 + [('reverse', 20)])
    assert turned == pytest.approx(kept[::-1])
    if mode not in ('drops', 'fire'):  # these draw from the shared generator
        fresh = run([('forward', 20)])
        layer = MovingLayer(mode, np.random.default_rng(1))
        look = Look(RGB, speed=30, release=2000)
        for _ in range(3):
            layer.frame(1.0, 0.8, 0.05, look, 'forward', 21)
        assert layer.frame(1.0, 0.8, 0.05, look, 'forward', 20) == pytest.approx(fresh)
