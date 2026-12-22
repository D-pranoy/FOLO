"""The wipe mode (docs/specs/effects/mode-wipe.md)."""

from __future__ import annotations

import numpy as np

from .common import Array, Look, Mode
from .hits import Hits


class Wipe(Mode):
    def __init__(self, length: int, rng: np.random.Generator) -> None:
        super().__init__(length, rng)
        self._hits = Hits()
        self._count = 0
        self._progress = 0.0

    def frame(self, x: float, v: float, dt: float, look: Look) -> Array:
        if self._hits.step(x, dt):
            self._count += 1
            self._progress = 0.0
        self._progress = min(1.0, self._progress + look.speed * dt / self.length)
        front = self.length * (1.0 - (1.0 - self._progress) ** 2)

        shades = len(look.palette)
        current = look.palette[self._count % shades]
        if look.width >= 100.0:
            share = self._share(0.0, front)
            line = look.palette[(self._count - 1) % shades] * (1.0 - share) + current * share
        else:
            line = current * self._share(front - look.size(self.length, 1.0), front)
        if self._count % 2:
            line = line[::-1]
        return line * look.lifted(v)

    def _share(self, start: float, end: float) -> Array:
        """How much of each cell lies between two places on the line, steps x 1."""
        cells = np.arange(self.length)
        inside = np.minimum(cells + 1, end) - np.maximum(cells, start)
        return np.clip(inside, 0.0, 1.0)[:, None]
