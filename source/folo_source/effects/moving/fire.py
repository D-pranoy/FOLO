"""The fire mode (docs/specs/effects/mode-fire.md)."""

from __future__ import annotations

import math

import numpy as np

from .common import Array, Look, Mode


class Fire(Mode):
    def __init__(self, length: int, rng: np.random.Generator) -> None:
        super().__init__(length, rng)
        self._heat = np.zeros(length)
        self._rise = 0.0
        self._time = 0.0
        self._place = np.arange(length) / length
        self._sparks = max(1, round(0.06 * length))

    def frame(self, x: float, v: float, dt: float, look: Look) -> Array:
        level = look.lifted(v)
        heat = self._heat
        self._time += dt

        self._rise, whole = math.modf(self._rise + look.speed * dt)
        moved = min(int(whole), self.length)
        if moved:
            heat[moved:] = heat[: self.length - moved].copy()
            heat[:moved] = 0.0

        heat[1:-1] = 0.25 * heat[:-2] + 0.5 * heat[1:-1] + 0.25 * heat[2:]

        reach = self.length * (1.0 + 4.0 * level)
        heat *= np.exp(-self._cooling() * max(look.speed, 1.0) * dt / reach)

        if self.rng.random() < 0.3 + 0.5 * level:
            burst = (0.55 + 0.45 * level) * self.rng.uniform(0.6, 1.0)
            sparks = burst * self.rng.uniform(0.85, 1.0, self._sparks)
            heat[: self._sparks] = np.maximum(heat[: self._sparks], sparks)

        return look.colors(heat) * np.minimum(1.0, 1.8 * heat)[:, None]

    def _cooling(self) -> Array:
        """The cooling rate along the line at this moment."""
        first = np.cos(2.0 * math.pi * 4.744 * self._place + 4.0 * math.pi * self._time)
        second = np.cos(2.0 * math.pi * 13.44 * self._place - 1.2 * math.pi * self._time)
        return 7.0 + 2.45 * (first - second)
