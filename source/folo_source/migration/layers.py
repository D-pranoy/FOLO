"""
A v1 configuration as v2 documents have it: its segments as audio-visualizer
layers on one strip surface (the mapping in
docs/specs/config-model.md#migration-from-the-current-studiojson-version-1).
"""

from typing import Any

from folo_source.effects.visualizers import EFFECT_ID, VERSION

# A segment's fields that are the audio visualizer's parameters, unchanged
# (show.json's AudioVisualizerParams)
PARAMS = (
    'freq_lo',
    'freq_hi',
    'trigger',
    'beats',
    'threshold',
    'ceiling',
    'gain',
    'curve',
    'attack',
    'release',
    'floor',
    'mode',
    'direction',
    'speed',
    'width',
    'peak',
    'palette',
)


def surface_from_v1(config: dict[str, Any]) -> dict[str, Any]:
    """The strip surface of a v1 config: its LEDs, background and master."""
    return {
        'id': 'main',
        'kind': 'strip',
        'resolution': {'width': config['led_count'], 'height': 1},
        'role': 'strip.main',
        'background': config['background'],
        'master': config['master'],
    }


def layers_from_v1(config: dict[str, Any]) -> list[dict[str, Any]]:
    """A v1 config's segments as audio-visualizer layers, in the same order."""
    return [
        {
            'id': seg['id'],
            'name': seg['name'],
            'effect': {'id': EFFECT_ID, 'version': VERSION},
            'params': {key: seg[key] for key in PARAMS},
            'region': {'kind': 'cells', 'start': seg['start'], 'end': seg['end']},
            'blend': 'max',
            'axis': 'linear_x',
            'enabled': seg['enabled'],
            'solo': seg['solo'],
            'lane': seg['lane'],
        }
        for seg in config['segments']
    ]
