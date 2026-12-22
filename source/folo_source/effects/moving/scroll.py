"""The scroll mode (docs/specs/effects/mode-scroll.md)."""

from __future__ import annotations

import math

import numpy as np

from .common import Array, Look, Mode


class Scroll(Mode):
    def __init__(self, length: int, rng: np.random.Generator) -> None:
        super().__init__(length, rng)
        self._trail = np.zeros((length, 3))
        self._distance = 0.0

    def frame(self, x: float, v: float, dt: float, look: Look) -> Array:
        trail = self._trail
        trail *= math.exp(-3.0 * max(look.speed, 1.0) * dt / look.size(self.length, 1.0))

        self._distance, whole = math.modf(self._distance + look.speed * dt)
        moved = min(int(whole), self.length)
        if moved:
            trail[moved:] = trail[: self.length - moved].copy()

        entering = v * look.color(v)
        trail[:moved] = entering
        trail[0] = np.maximum(trail[0], entering)
        return np.maximum(trail, look.backdrop(self.length))
