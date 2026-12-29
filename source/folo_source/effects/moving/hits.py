"""The hits that drops and wipe react to (docs/specs/effects/modes-common.md#hits)."""

from __future__ import annotations

import math

FIRES_AT = 0.5
ARMS_BELOW = 0.25
MIN_GAP = 0.06  # seconds
ROUNDING = 1e-9  # a sum of time steps may fall this short of MIN_GAP


class Hits:
    def __init__(self) -> None:
        self._armed = True
        self._since = math.inf

    def step(self, x: float, dt: float) -> bool:
        """Whether this frame is a hit, from its target `x`."""
        self._since += dt
        if x < ARMS_BELOW:
            self._armed = True
        if x < FIRES_AT or not self._armed or self._since < MIN_GAP - ROUNDING:
            return False
        self._armed = False
        self._since = 0.0
        return True
