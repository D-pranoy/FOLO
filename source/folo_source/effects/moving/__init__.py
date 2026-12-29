"""
The audio visualizer's moving modes, rewritten clean-room from their
specifications in docs/specs/effects/ (RB-09 code change 8, ADR-0038 D23).
Change a mode here only from its specification (docs/specs/effects/README.md).
"""

from __future__ import annotations

import numpy as np

from .common import Array, Look, Mode, line_length, line_steps
from .drops import Drops
from .fire import Fire
from .flow import Flow
from .scan import Scan
from .scroll import Scroll
from .wipe import Wipe

__all__ = ['MODES', 'Look', 'MovingLayer']

MODES: dict[str, type[Mode]] = {
    'scroll': Scroll,
    'drops': Drops,
    'scan': Scan,
    'wipe': Wipe,
    'flow': Flow,
    'fire': Fire,
}


class MovingLayer:
    """A layer in a moving mode: keeps the mode's state and places its line on the cells."""

    def __init__(self, mode: str, rng: np.random.Generator) -> None:
        self._make = MODES[mode]
        self._rng = rng
        self._mode: Mode | None = None

    def frame(self, x: float, v: float, dt: float, look: Look, direction: str, cells: int) -> Array:
        """
        The next frame, cells x RGB on the 0-255 scale. `x`: the band's target;
        `v`: its smoothed level; `dt`: seconds since the layer's last frame.
        """
        if cells < 1:
            return np.zeros((0, 3))
        length = line_length(direction, cells)
        if self._mode is None or self._mode.length != length:
            self._mode = self._make(length, self._rng)
        return self._mode.frame(x, v, dt, look)[line_steps(direction, cells)]
