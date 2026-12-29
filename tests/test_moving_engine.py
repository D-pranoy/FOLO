"""
The audio visualizer draws the moving modes with the rewritten package
(folo_source/effects/moving): the beat trigger, which the Bar and Multicolor
bar scenes depend on, and when a mode's state is kept or starts over.
"""

from __future__ import annotations

from typing import Any

import numpy as np
import numpy.typing as npt
import pytest

from folo_source.effects.base import LayerSpec
from folo_source.effects.colors import hex_to_rgb
from folo_source.effects.visualizers import AudioVisualizer
from folo_source.inputs.audio.analyzer import SAMPLERATE, Analyzer, Spectrum, channel_peaks
from folo_source.signals.beat import ONSET_DELAY, BeatTracker
from tests import golden_cases, synth

DT = 0.01
CELLS = 40
BEAT_SCENES = ('ledfx-bar', 'ledfx-multicolor-bar')

Line = npt.NDArray[np.float64]


class Beats:
    """A beat tracker whose beats the test decides."""

    def __init__(self) -> None:
        self.now = False

    def fired(self, every: float = 1.0) -> bool:
        return self.now


def scene_params(scene: str) -> dict[str, Any]:
    segments = golden_cases.rewritten_segments(scene, CELLS)
    assert len(segments) == 1
    params = golden_cases.make_config(CELLS, segments)['segments'][0]
    assert (params['mode'], params['trigger'], params['beats']) == ('wipe', 'beat', 1.0)
    return params


def visualizer(params: dict[str, Any], colors: tuple[str, ...] = ()) -> AudioVisualizer:
    effect = AudioVisualizer(Analyzer(), np.random.default_rng(1))
    effect.prepare([LayerSpec('a', params, CELLS, True)], colors)
    return effect


def draw(effect: AudioVisualizer, spectrum: Spectrum, beat: Any = None, frames: int = 1) -> Line:
    """The last of `frames` frames."""
    for _ in range(frames - 1):
        effect.render(spectrum, DT, beat)
    line = effect.render(spectrum, DT, beat)[0][0]
    assert line is not None
    return line


def hum(gain: float) -> Spectrum:
    """A steady 100 Hz tone, in the band of both scenes."""
    analyzer = Analyzer()
    spectrum = Spectrum.silent()
    mono = synth.tone(100.0, 0.3, gain, 10.0)
    for frames in synth.packets(synth.capture(np.column_stack((mono, mono)))):
        spectrum = analyzer.push(frames, channel_peaks(frames))
    return spectrum


def resting_color(line: Line) -> list[float]:
    """The one color of the lit cells, at full brightness."""
    lit: Line = line[line.max(axis=1) > 0]
    assert len(lit), 'the strip is dark'
    assert np.allclose(lit, lit[0])
    return (lit[0] / lit[0].max()).tolist()


def palette_color(params: dict[str, Any], number: int) -> Any:
    palette = params['palette']
    color = hex_to_rgb(palette[number % len(palette)])
    return pytest.approx([channel / max(color) for channel in color])


@pytest.mark.parametrize('scene', BEAT_SCENES)
def test_each_beat_sweeps_the_next_color_once(scene: str) -> None:
    params = scene_params(scene)
    effect, beat, spectrum = visualizer(params), Beats(), hum(0.5)
    for number in range(11):  # past the eighth color, so the palette wraps
        beat.now = number > 0  # the first round comes before any beat
        draw(effect, spectrum, beat)
        beat.now = False
        line = draw(effect, spectrum, beat, frames=49)  # 120 BPM
        assert resting_color(line) == palette_color(params, number)
        lit = np.flatnonzero(line.max(axis=1) > 0)
        if params['width'] < 100:  # the bar rests at the end it reached
            assert len(lit) == 12  # 30 % of the strip
            assert (lit[-1] == CELLS - 1) if number % 2 == 0 else (lit[0] == 0)
        else:
            assert len(lit) == CELLS


@pytest.mark.parametrize('scene', BEAT_SCENES)
def test_a_sweep_starts_on_the_beats_own_frame(scene: str) -> None:
    effect, beat, spectrum = visualizer(scene_params(scene)), Beats(), hum(0.5)
    before = draw(effect, spectrum, beat, frames=50)
    beat.now = True
    after = draw(effect, spectrum, beat)
    # The first beat sweeps back from the far end, several cells in its first frame
    assert after[-1] != pytest.approx(before[-1])


@pytest.mark.parametrize('scene', BEAT_SCENES)
def test_no_sweep_without_a_beat_or_when_the_band_is_silent(scene: str) -> None:
    params = scene_params(scene)
    beat = Beats()
    beat.now = True
    for spectrum, tracker in ((hum(0.5), None), (hum(0.5), Beats()), (Spectrum.silent(), beat)):
        effect = visualizer(params)
        line = draw(effect, spectrum, tracker, frames=100)
        assert resting_color(line) == palette_color(params, 0)


def test_multicolor_bar_follows_the_beats_of_a_song() -> None:
    """With the real tracker: one color on per beat it fires."""
    params = scene_params('ledfx-multicolor-bar')
    effect = visualizer(params)
    beat = BeatTracker(Analyzer().freqs, SAMPLERATE)
    beat.lead = ONSET_DELAY
    beats = checked = since = 0
    for packet in golden_cases.analyse(('song', 0.0, False)):
        beat.push(packet.spectrum, packet.frames)
        since += 1
        if beat.fired(1.0):
            beats += 1
            since = 0
        line = effect.render(packet.spectrum, packet.dt, beat)[0][0]
        if since == 20:  # the sweep takes 5 frames
            assert line is not None
            assert resting_color(line) == palette_color(params, beats)
            checked += 1
    assert checked >= 8, f'{beats} beats fired'


SCROLL: dict[str, Any] = {'mode': 'scroll', 'speed': 100, 'width': 100, 'floor': 0.0}


def scrolled() -> tuple[AudioVisualizer, dict[str, Any]]:
    """A scroll layer whose trail reaches past its first cells, and its parameters."""
    params = {**scene_params('ledfx-bar'), **SCROLL, 'trigger': 'level', 'release': 0.0}
    effect = visualizer(params)
    spectrum = hum(0.5)
    line = draw(effect, spectrum, frames=20)
    assert line[:20].max(axis=1).min() > 0
    return effect, params


def test_a_changed_setting_keeps_the_modes_state() -> None:
    effect, params = scrolled()
    effect.prepare([LayerSpec('a', dict(params, speed=50), CELLS, True)])
    assert draw(effect, Spectrum.silent())[5:20].max() > 0


@pytest.mark.parametrize('between', ['scan', 'pulse'])
def test_a_changed_mode_starts_over(between: str) -> None:
    effect, params = scrolled()
    silent = Spectrum.silent()
    effect.prepare([LayerSpec('a', dict(params, mode=between), CELLS, True)])
    draw(effect, silent)
    effect.prepare([LayerSpec('a', params, CELLS, True)])
    assert draw(effect, silent)[5:].max() == 0


def test_album_colors_replace_the_palette() -> None:
    params = scene_params('ledfx-multicolor-bar')
    line = draw(visualizer(params, colors=('#00FF00',)), hum(0.5))
    assert line[:, 1].min() > 0
    assert line[:, [0, 2]].max() == 0
