"""
The LedFx-inspired scenes rewritten clean-room (RB-09 code change 8, ADR-0038
D23): each scene in `packs/folo/effects` is what the table of its specification
in docs/specs/effects/ says, and the gate's list marks exactly these scenes
`rewritten`. Their frames are pinned by the built-in goldens
(tests/test_golden_renderer.py, tests/test_builtin_packs.py).
"""

from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Any

import pytest

from scripts.rewritten_scenes import SCENES
from tests.test_clean_room_gate import rows

ROOT = Path(__file__).resolve().parent.parent
SPECS = ROOT / 'docs' / 'specs' / 'effects'
EFFECT_SCENES = ROOT / 'packs' / 'folo' / 'effects' / 'scenes'
COLOR = re.compile(r'^\| (?P<name>[a-z]+) \| `(?P<value>#[0-9A-F]{6})` \|$', re.MULTILINE)
# ledfx-scenes.md: what every layer has unless its table says otherwise
DEFAULTS = {
    'gain': 1,
    'peak': False,
    'curve': 1,
    'floor': 0,
    'beats': 1,
    'speed': 120,
    'width': 20,
}

# How the specifications write negative numbers and ranges
MINUS, EN_DASH = '\u2212', '\u2013'

Json = Any


def colors() -> dict[str, str]:
    """The colors' table of the shared definitions, in its order."""
    text = (SPECS / 'ledfx-scenes.md').read_text(encoding='utf-8')
    found = {m['name']: m['value'] for m in COLOR.finditer(text)}
    assert len(found) == 8
    return found


def pair(cell: str, separator: str) -> list[float]:
    """Two numbers of a cell; the specifications write a minus sign, not a hyphen."""
    low, high = cell.replace(MINUS, '-').split(separator)
    return [float(low), float(high)]


def palette(cell: str) -> list[str]:
    known = colors()
    if cell == 'all eight, in table order':
        return list(known.values())
    return [known[name] for name in cell.split(', ')]


def specified_layers(item_id: str) -> list[tuple[list[float], Json]]:
    """The region and the parameters of each row of a specification's table."""
    text = (SPECS / f'{item_id}.md').read_text(encoding='utf-8')
    table = [line for line in text.splitlines() if re.match(r'^\| \d+ \|', line)]
    layers: list[tuple[list[float], Json]] = []
    for number, line in enumerate(table, start=1):
        cells = [cell.strip() for cell in line.strip('|').split('|')]
        index, region, band, trigger, levels, times, mode, direction, other, shades = cells
        assert index == str(number), item_id
        freq_lo, freq_hi = pair(band, EN_DASH)
        threshold, ceiling = pair(levels, ' / ')
        attack, release = pair(times, ' / ')
        params: Json = {
            **DEFAULTS,
            'freq_lo': freq_lo,
            'freq_hi': freq_hi,
            'trigger': trigger,
            'threshold': threshold,
            'ceiling': ceiling,
            'attack': attack,
            'release': release,
            'mode': mode.strip('`'),
            'direction': direction,
            'palette': palette(shades),
        }
        if other != '-':
            for setting in other.split(', '):
                key, value = setting.split(' ')
                assert key in DEFAULTS, (item_id, setting)
                params[key] = float(value)
        layers.append(([0.0, 1.0] if region == 'all' else pair(region, EN_DASH), params))
    assert layers, item_id
    return layers


@pytest.mark.parametrize('item_id', sorted(SCENES))
def test_the_scene_is_what_its_specification_says(item_id: str) -> None:
    item = json.loads((EFFECT_SCENES / f'{item_id}.json').read_text(encoding='utf-8'))
    title = (SPECS / f'{item_id}.md').read_text(encoding='utf-8').splitlines()[0]
    assert title == f'# The {item["scene"]["name"]} scene (`{item_id}`)'
    assert item['scene']['tags'] == ['LedFx']
    assert item['description'].startswith('LedFx-inspired. ')
    layers = item['scene']['layers_by_role']['strip.main']
    specified = specified_layers(item_id)
    assert len(layers) == len(specified)
    for layer, (region, params) in zip(layers, specified, strict=True):
        assert layer['params'] == params, layer['name']
        assert layer['region']['kind'] == 'relative'
        assert layer['region']['snap'] == 'nearest'
        # the tables round thirds and sixths of the strip to six decimals
        placed = [layer['region']['start'], layer['region']['end']]
        assert placed == pytest.approx(region, abs=1e-6), layer['name']
        assert layer['blend'] == 'max'
        assert layer['enabled'] is True
        assert layer['solo'] is False


def test_the_gate_lists_exactly_these_scenes_as_rewritten() -> None:
    listed = {
        row['id']
        for row in rows()
        if row['status'] == 'rewritten' and row['id'].startswith('ledfx-')
    }
    assert listed == set(SCENES)
