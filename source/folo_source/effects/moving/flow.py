"""The flow mode (docs/specs/effects/mode-flow.md)."""

from __future__ import annotations

import math

import numpy as np

from .common import Array, Look, Mode

TURN = 2.0 * math.pi


class Flow(Mode):
    def __init__(self, length: int, rng: np.random.Generator) -> None:
        super().__init__(length, rng)
        self._distance = 0.0

    def frame(self, x: float, v: float, dt: float, look: Look) -> Array:
        self._distance += look.speed * (0.4 + 2.6 * v) * dt
        gone = self._distance
        cells = np.arange(self.length)
        wave = look.size(self.length, 2.0)
        total = (
            np.sin(TURN * (cells - gone) / wave)
            + 0.8 * np.sin(TURN * (0.53284 * cells + 0.29927 * gone) / wave + 1.7)
            + 0.5 * np.sin(TURN * (cells + 0.3 * gone) / (2.3 * wave) + 4.1)
        )
        # The clip only catches rounding: the weights add up to 2.3
        bright = np.clip(0.5 + 0.5 * total / 2.3, 0.0, 1.0) ** 1.6
        place = cells / self.length + gone / (3.0 * self.length) + 0.25 * bright
        folded = 1.0 - np.abs(1.0 - place % 2.0)
        return look.colors(folded) * bright[:, None] * look.lifted(v)
