"""The drops mode (docs/specs/effects/mode-drops.md)."""

from __future__ import annotations

import math
from dataclasses import dataclass

import numpy as np

from .common import Array, Look, Mode
from .hits import Hits

MOST = 32
GONE_BELOW = 0.02


@dataclass(slots=True)
class Ripple:
    center: float
    shade: float  # its place in the palette
    strength: float
    age: float = 0.0


class Drops(Mode):
    def __init__(self, length: int, rng: np.random.Generator) -> None:
        super().__init__(length, rng)
        self._hits = Hits()
        self._ripples: list[Ripple] = []

    def frame(self, x: float, v: float, dt: float, look: Look) -> Array:
        if self._hits.step(x, dt) and len(self._ripples) < MOST:
            center = self.rng.uniform(0.0, self.length - 1)
            self._ripples.append(Ripple(center, self.rng.uniform(), x))

        half = look.size(self.length, 1.5) / 2.0
        fade_time = max(look.release / 1000.0, 0.02)
        out = look.backdrop(self.length)
        cells = np.arange(self.length)
        alive: list[Ripple] = []
        for ripple in self._ripples:
            ripple.age += dt
            fade = math.exp(-ripple.age / fade_time)
            radius = look.speed * ripple.age
            farthest = max(ripple.center, self.length - 1 - ripple.center)
            if fade < GONE_BELOW or radius - half >= farthest:
                continue
            alive.append(ripple)
            away = np.abs(np.abs(cells - ripple.center) - radius)
            shape = np.maximum(0.0, 1.0 - away / half)
            color = look.color(ripple.shade) * ripple.strength * fade
            np.maximum(out, shape[:, None] * color, out=out)
        self._ripples = alive
        return out
