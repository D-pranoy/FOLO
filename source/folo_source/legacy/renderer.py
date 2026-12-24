"""
The legacy studio's renderer: today's v1 config drawn through the new
pipeline, its segments as audio-visualizer layers on one strip surface (the
mapping in docs/specs/config-model.md#migration-from-the-current-studiojson-version-1),
with the ambient light, which stays here until the controller takes it over
(RB-08).
"""

from collections.abc import Sequence
from typing import Any

import numpy as np

from folo_source.effects.base import Levels
from folo_source.inputs.audio.analyzer import Analyzer, Spectrum
from folo_source.legacy.ambient import Ambient
from folo_source.migration.layers import layers_from_v1, surface_from_v1
from folo_source.surfaces.renderer import SurfaceRenderer


class Renderer:
    """
    Turns the spectrum into LED colours according to a v1 config's segments,
    and blends in the ambient light.
    """

    def __init__(self, analyzer: Analyzer, rng: np.random.Generator | None = None) -> None:
        self.analyzer = analyzer
        self.ambient = Ambient()
        self.surface = SurfaceRenderer(analyzer, rng)
        self._config: dict[str, Any] | None = None
        self._strip: dict[str, Any] = {}
        self._layers: list[dict[str, Any]] = []

    @property
    def rng(self) -> np.random.Generator:
        return self.surface.rng

    @rng.setter
    def rng(self, rng: np.random.Generator) -> None:
        self.surface.rng = rng

    def render(
        self,
        config: dict[str, Any],
        spectrum: Spectrum,
        dt: float,
        beat: Any = None,
        colors: Sequence[str] = (),
        paused: bool = False,
    ) -> tuple[bytes, Levels]:
        """
        Returns the LED colours as bytes and
        {segment id: (level dB, value, recent average dB)}, unrounded (see
        shown_levels). `beat`: a BeatTracker pushed with the same audio (beat
        triggers stay dark without one). `colors`: the album art's colours,
        used instead of the palettes. `paused`: the player is paused.
        """
        if config is not self._config:
            # The store replaces the config on every change and never edits it
            self._config = config
            self._strip = surface_from_v1(config)
            self._layers = layers_from_v1(config)
        out, levels = self.surface.compose(
            self._strip, self._layers, spectrum, dt, beat, tuple(colors)
        )
        out = self.ambient.blend(out, config, spectrum, dt, paused)
        SurfaceRenderer.finish(out, config['master'])
        return out.astype(np.uint8).tobytes(), levels
