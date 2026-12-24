"""
The ambient light as the golden frames have it: what `reactive` and `ambient`
of a v1 config did in the studio. The light belongs to the controller now
(crates/folo-compositor, RB-08); this copy is the reference its frames are
checked against, so tests/golden/renderer/ambient-*.png and
tests/golden/ambient/*-expected.png can still be rendered here.
"""

from __future__ import annotations

import math
from typing import Any

import numpy as np
import numpy.typing as npt

from folo_source.effects.colors import hex_to_rgb
from folo_source.inputs.audio.analyzer import QUIET_DB, Spectrum

FADE_IN = 1.5  # seconds to fade into the ambient light
FADE_OUT = 0.15  # seconds back to the reactive look, so the first beat shows
BREATHE_PERIOD = 8.0  # seconds per breath of the breathe style
BREATHE_LOW = 0.3  # breathe style: dimmest point, as a share of the color
# With now_playing.pause_ambient, auto mode switches as soon as the player is
# paused and the audio has been quiet this long
PAUSE_QUIET = 0.3

Values = npt.NDArray[np.float64]


class AmbientLight:
    """
    Crossfades between the reactive frame and the ambient light of a v1
    config. `amount` is 0 for the reactive look and 1 for the ambient light;
    `quiet` counts the seconds the audio has been silent.
    """

    def __init__(self, config: dict[str, Any]) -> None:
        self.reactive: str = config['reactive']
        self.ambient: dict[str, Any] = config['ambient']
        self.on_pause: bool = config['now_playing']['pause_ambient']
        self.amount = 0.0
        self.quiet = 0.0
        self.phase = 0.0

    def _wanted(self, paused: bool) -> float:
        """1 for the ambient light, 0 for the reactive look."""
        if self.reactive == 'off':
            return 1.0
        if self.reactive == 'auto':
            idle = float(self.ambient['idle_after'])
            if paused and self.on_pause:
                idle = min(idle, PAUSE_QUIET)
            if self.quiet >= idle:
                return 1.0
        return 0.0

    def _update(self, spectrum: Spectrum, dt: float, paused: bool) -> None:
        self.quiet = 0.0 if spectrum.loudest >= QUIET_DB else self.quiet + dt
        self.phase = (self.phase + dt / BREATHE_PERIOD) % 1.0
        want = self._wanted(paused)
        if want > self.amount:
            self.amount = min(want, self.amount + dt / FADE_IN)
        elif want < self.amount:
            self.amount = max(want, self.amount - dt / FADE_OUT)

    def _color(self) -> Values:
        rgb = np.array(hex_to_rgb(self.ambient['color']), dtype=np.float64) * self.ambient['level']
        if self.ambient['style'] == 'breathe':
            breath = 0.5 - 0.5 * math.cos(2.0 * math.pi * self.phase)
            rgb *= BREATHE_LOW + (1.0 - BREATHE_LOW) * breath
        return rgb

    def blend(self, out: Values, spectrum: Spectrum, dt: float, paused: bool = False) -> Values:
        """Mixes the light into `out` (leds x rgb, before `master`), a step of `dt` seconds."""
        self._update(spectrum, dt, paused)
        if self.amount <= 0.0:
            return out
        a = self.amount * self.amount * (3.0 - 2.0 * self.amount)  # eased
        return out * (1.0 - a) + self._color() * a
