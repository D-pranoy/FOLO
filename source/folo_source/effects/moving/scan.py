"""The scan mode (docs/specs/effects/mode-scan.md)."""

from __future__ import annotations

import numpy as np

from .common import Array, Look, Mode


class Scan(Mode):
    def __init__(self, length: int, rng: np.random.Generator) -> None:
        super().__init__(length, rng)
        self._start = 0.0  # where the eye begins
        self._heading = 1.0

    def frame(self, x: float, v: float, dt: float, look: Look) -> Array:
        size = look.size(self.length, 1.0)
        travel = self.length - size
        self._start += self._heading * look.speed * v * dt
        if self._start >= travel:
            self._start, self._heading = travel, -1.0
        elif self._start <= 0.0:
            self._start, self._heading = 0.0, 1.0

        middle = self._start + size / 2.0
        soft = min(max(size / 4.0, 0.5), 2.0)
        away = np.abs(np.arange(self.length) + 0.5 - middle)
        covered = np.clip(0.5 + (size / 2.0 - away) / soft, 0.0, 1.0)
        return covered[:, None] * look.color(middle / self.length) * look.lifted(v)
