"""What the moving modes share (docs/specs/effects/modes-common.md)."""

from __future__ import annotations

import math
from abc import ABC, abstractmethod
from dataclasses import dataclass

import numpy as np
import numpy.typing as npt

Array = npt.NDArray[np.float64]
Steps = npt.NDArray[np.intp]


@dataclass(frozen=True, slots=True)
class Look:
    """A layer's settings as the modes use them."""

    palette: Array  # colors x RGB, 0-255
    floor: float = 0.0  # the idle glow, 0-1
    speed: float = 120.0  # cells per second
    width: float = 20.0  # the size, 1-100 %
    release: float = 200.0  # ms

    def size(self, length: int, least: float) -> float:
        """The size in cells of a line of `length`, at least `least`."""
        return max(least, self.width / 100.0 * length)

    def lifted(self, v: float) -> float:
        """The level raised by the glow."""
        return self.floor + (1.0 - self.floor) * v

    def colors(self, t: Array) -> Array:
        """The palette at positions 0-1, as len(t) x RGB."""
        last = len(self.palette) - 1
        place = np.clip(t, 0.0, 1.0) * last
        below = np.minimum(place.astype(np.intp), max(last - 1, 0))
        above = np.minimum(below + 1, last)
        part = (place - below)[:, None]
        low = self.palette[below]
        return low + (self.palette[above] - low) * part

    def color(self, t: float) -> Array:
        return self.colors(np.array([t]))[0]

    def backdrop(self, length: int) -> Array:
        """The palette along the line, at the glow."""
        return self.floor * self.colors(np.arange(length) / max(length - 1, 1))


class Mode(ABC):
    """One layer's moving mode and its state, on a line of `length` steps."""

    def __init__(self, length: int, rng: np.random.Generator) -> None:
        self.length = length
        self.rng = rng

    @abstractmethod
    def frame(self, x: float, v: float, dt: float, look: Look) -> Array:
        """The next frame, steps x RGB. `x`: the target; `v`: the smoothed level."""


def line_steps(direction: str, cells: int) -> Steps:
    """The step of the line that each cell of a layer shows."""
    cell = np.arange(cells)
    if direction == 'reverse':
        return cells - 1 - cell
    if direction == 'center':
        # abs(i - (cells - 1) / 2) rounded down, in whole numbers
        return np.abs(2 * cell - (cells - 1)) // 2
    if direction == 'edges':
        return np.minimum(cell, cells - 1 - cell)
    return cell


def line_length(direction: str, cells: int) -> int:
    return math.ceil(cells / 2) if direction in ('center', 'edges') else cells
