"""
The clamper corpus (RB-02 step 4): v2 documents of every kind, mostly
plausible and partly junk, and what folo_source/contracts/clamp.py makes of them.
The node's Rust clamper must give the same outputs
(crates/folo-protocol/tests/corpus.rs). New ids are numbered.

The entries after the generated ones are written by hand (EXTRA_CASES): they
cover what a later change to the schemas added, such as the screen input and
effect (ADR-0037) and the content library (ADR-0038). The generated ones depend
on the whole shape of the schemas, so they are not regenerated for such a
change: the committed file keeps its entries and gets the new ones appended.
"""

from __future__ import annotations

import itertools
import json
from functools import cache
from pathlib import Path
from typing import Any

from hypothesis import HealthCheck, Phase, given, settings

from folo_source.contracts import clamp as c
from tests import schema_strategies

CORPUS = Path(__file__).parent / 'corpus' / 'clamp_v2.json'
SIZE = 300

Json = Any

# Documents for what was added after the generated entries were made, as (definition, input)
EXTRA_CASES: list[tuple[str, Json]] = [
    # ADR-0037: the screen effect's parameters, junk and missing
    (
        'ShowDocument',
        {
            'scenes': [
                {
                    'id': 'scene-screen',
                    'layers_by_role': {
                        'canvas.main': [
                            {
                                'id': 'screen-1',
                                'effect': {'id': 'screen'},
                                'region': {'kind': 'rect', 'x': 0.1, 'y': 0.2, 'width': 0.5},
                                'params': {
                                    'mode': 'wall',
                                    'edge_depth': 9,
                                    'margins': {'top': -1, 'bottom': 0.9, 'left': 'x', 'extra': 1},
                                    'brightness': 99,
                                    'saturation': -2,
                                    'smoothing': 5000,
                                    'bars': 'maybe',
                                    'unknown': True,
                                },
                            },
                            {'id': 'screen-2', 'effect': {'id': 'screen'}, 'params': {}},
                            {
                                'id': 'screen-3',
                                'effect': {'id': 'screen'},
                                'params': {
                                    'mode': 'edge',
                                    'edge_depth': 0.3,
                                    'margins': {
                                        'top': 0.1,
                                        'bottom': 0.05,
                                        'left': 0,
                                        'right': 0.45,
                                    },
                                    'brightness': 1.5,
                                    'saturation': 0,
                                    'smoothing': 0,
                                    'bars': 'ignore',
                                },
                            },
                        ]
                    },
                }
            ]
        },
    ),
    # ADR-0037: the screen input's black bars and profile
    (
        'SourcesDocument',
        {
            'sources': [
                {
                    'id': 'local',
                    'inputs': {
                        'screens': [
                            {},
                            {
                                'id': 'x' * 200,
                                'enabled': True,
                                'black_bars': {'preset': '16:9', 'mode': 'osd', 'threshold': 0.9},
                                'profile': 'game',
                            },
                            {
                                'id': 'display-1',
                                'enabled': True,
                                'black_bars': {
                                    'preset': '21:9',
                                    'mode': 'letterbox',
                                    'threshold': 0,
                                },
                                'profile': 'cinema',
                            },
                            {'id': 'display-2', 'black_bars': 'auto'},
                        ]
                    },
                }
            ]
        },
    ),
    # ADR-0037: the capture agent's restore token in secrets.json
    ('SecretsDocument', {'capture': {'restore_token': 'abc-123'}}),
    ('SecretsDocument', {'capture': {'restore_token': 't' * 300, 'extra': 1}}),
    ('SecretsDocument', {'capture': {}}),
    ('SecretsDocument', {'capture': 5}),
    # ADR-0038 D14: snap on relative regions; D11: provenance's hash and a 65-character pack;
    # D13: remembered bindings; D19: a long default_scene
    (
        'ShowDocument',
        {
            'default_scene': 'folo/genres:' + 'e' * 200,
            'bindings': [
                {'zone': 'default', 'scene': 'folo/genres:edm', 'roles': {'strip.main': 'main'}},
                {
                    'zone': 'z' * 80,
                    'scene': 's' * 300,
                    'roles': {'strip.main': 5, 'canvas.room': ''},
                },
                {'zone': 'default', 'extra': True},
                'junk',
            ],
            'scenes': [
                {
                    'id': 'current',
                    'provenance': {
                        'pack': 'a' * 32 + '/' + 'b' * 32,
                        'version': '1.0.0',
                        'item': 'edm',
                        'hash': '0123456789abcdef' * 4,
                    },
                    'layers_by_role': {
                        'strip.main': [
                            {
                                'id': '1',
                                'region': {
                                    'kind': 'relative',
                                    'start': 0.35,
                                    'end': 0.65,
                                    'snap': 'nearest',
                                },
                            },
                            {
                                'id': '2',
                                'region': {
                                    'kind': 'relative',
                                    'start': 0,
                                    'end': 0.5,
                                    'snap': 'round',
                                },
                            },
                            {
                                'id': '3',
                                'region': {'kind': 'relative', 'end': 0.2, 'snap': 'cover'},
                            },
                        ]
                    },
                },
                {'id': 'other', 'provenance': {'pack': 'folo/core', 'hash': 'ABC'}},
            ],
        },
    ),
    ('ShowDocument', {'bindings': 'none', 'default_scene': 7}),
    # ADR-0038 D17: description and hints on items, categories in the manifest
    (
        'SceneItem',
        {
            'id': 'edm',
            'description': 'd' * 600,
            'hints': {'tempo': 'Fast', 'source': 'LedFx'},
            'scene': {'name': 'EDM festival', 'tags': ['EDM']},
        },
    ),
    ('SceneItem', {'id': 'x', 'description': 5, 'hints': ['not', 'an', 'object']}),
    (
        'ReactionItem',
        {
            'id': 'kick-punch',
            'name': 'Kick punch',
            'description': 'Sharp flash on every kick drum.',
            'hints': {'group': 'Low end', 'anim': 'kick', 'seconds': 0.5},
            'params': {'freq_lo': 40, 'freq_hi': 120, 'trigger': 'hits'},
        },
    ),
    ('PaletteItem', {'id': 'deep-night', 'description': '', 'colors': ['#0033cc', '2700K']}),
    (
        'PackManifest',
        {
            'id': 'folo/core',
            'version': '1.0.0',
            'categories': [
                {'id': 'electronic', 'name': 'Electronic', 'items': ['folo/genres:edm', 'x' * 200]},
                {'name': 'n' * 100, 'description': 'b' * 600, 'items': 'none'},
                3,
            ],
        },
    ),
    ('PackManifest', {'categories': {}}),
    # ADR-0013 D7: a zone's Hue sync modes, and the two values earlier drafts listed
    (
        'ZonesDocument',
        {
            'zones': [
                {'id': mode, 'hue_sync': {'mode': mode, 'configuration_id': 'area-1'}}
                for mode in ('off', 'import', 'export', 'two_way', 'managed', 'linked')
            ]
        },
    ),
    # Ids HTTP clients remove from a path get new ones; other ids with dots stay
    ('ZonesDocument', {'zones': [{'id': '.'}, {'id': '..'}, {'id': '...'}, {'id': '.a'}]}),
    # ADR-0050: ingest tokens; one whose kind can't be read is bound to its surfaces only
    (
        'ClientsDocument',
        {
            'ingest_tokens': [
                {
                    'id': 'ingest-1',
                    'name': 'Game',
                    'surfaces': [{'zone': 'desk', 'surface': 'main'}, {'surface': 'x'}, 'main'],
                    'key_hash': 'ab',
                },
                {'id': 'ingest-1', 'kind': 'local', 'surfaces': []},
                {'kind': 'everything', 'surfaces': [{'zone': 'z'}] * 20, 'extra': 1},
                'junk',
            ]
        },
    ),
    # ADR-0038 D16: a scene's knobs. What one would write without looking at the number it is
    # paired with, and where the UI stops it instead, which must come back as it was sent
    # (ui/src/lib/logic/node-rules.ts)
    (
        'ShowDocument',
        {
            'scenes': [
                {
                    'id': 'knob-raw',
                    'layers_by_role': {
                        'strip.main': [
                            {'id': str(n), 'params': params}
                            for n, params in enumerate(
                                [
                                    {'freq_lo': 7990, 'freq_hi': 6000},
                                    {'freq_lo': 5990, 'freq_hi': 6000},
                                    {'freq_lo': 10, 'freq_hi': 10},
                                    {'freq_lo': 123.456, 'freq_hi': 5000.005},
                                    {'freq_lo': 100.125, 'freq_hi': 200.375},
                                    {'threshold': -1, 'ceiling': -25},
                                    {'threshold': -44.25, 'ceiling': -20.35},
                                    {'trigger': 'hits', 'threshold': 4, 'ceiling': 1},
                                    {'trigger': 'hits', 'threshold': 39, 'ceiling': 5},
                                    {'trigger': 'beat', 'threshold': 5, 'ceiling': 7},
                                    {'gain': 1.23456, 'curve': 9, 'attack': -1, 'width': 0.5},
                                ]
                            )
                        ]
                    },
                },
                {
                    'id': 'knob-stops',
                    'layers_by_role': {
                        'strip.main': [
                            {'id': str(n), 'params': params}
                            for n, params in enumerate(
                                [
                                    {'freq_lo': 5882.35, 'freq_hi': 6000},
                                    {'freq_lo': 4000, 'freq_hi': 4080},
                                    {'freq_lo': 23529.41, 'freq_hi': 24000},
                                    {'threshold': -26, 'ceiling': -25},
                                    {'threshold': -60, 'ceiling': -59},
                                    {'trigger': 'hits', 'threshold': 11, 'ceiling': 12},
                                    {'trigger': 'hits', 'threshold': 4, 'ceiling': 5},
                                ]
                            )
                        ]
                    },
                },
                {
                    'id': 'knob-whole',
                    'layers_by_role': {
                        'strip.main': [
                            {'id': str(n), 'effect': {'id': 'blur'}, 'params': {'radius': radius}}
                            for n, radius in enumerate([0.2, 2.5, 3.5, 7.6, 99])
                        ]
                    },
                },
            ]
        },
    ),
]


def run(definition: str, value: Json) -> Json:
    """The clamped value, or {"error": "structural"}: the clampers must agree on that too."""
    counter = itertools.count(1)
    try:
        return c.clamp(definition, value, lambda: f'new{next(counter):04d}')
    except c.StructuralError:
        return {'error': 'structural'}


def generate(size: int = SIZE) -> list[dict[str, Json]]:
    found: list[tuple[str, Json]] = []

    @settings(
        max_examples=size,
        derandomize=True,
        database=None,
        phases=[Phase.generate],
        suppress_health_check=[
            HealthCheck.too_slow,
            HealthCheck.filter_too_much,
            HealthCheck.data_too_large,
            HealthCheck.large_base_example,
        ],
        deadline=None,
    )
    @given(schema_strategies.documents(finite=True))
    def gather(case: tuple[str, Json]) -> None:
        found.append(case)

    gather()
    entries: list[dict[str, Json]] = []
    for definition, value in found:
        # What is stored is what gets clamped: JSON sorts the keys
        stored = json.loads(json.dumps(value, sort_keys=True))
        entries.append(
            {'definition': definition, 'input': stored, 'output': run(definition, stored)}
        )
    return entries + extra_entries()


def extra_entries() -> list[dict[str, Json]]:
    return [
        {'definition': definition, 'input': stored, 'output': run(definition, stored)}
        for definition, value in EXTRA_CASES
        for stored in [json.loads(json.dumps(value, sort_keys=True))]
    ]


def dumps(entries: list[dict[str, Json]]) -> str:
    return (
        json.dumps({'entries': entries}, separators=(',', ':'), sort_keys=True, ensure_ascii=False)
        + '\n'
    )


@cache
def load() -> list[dict[str, Json]]:
    return json.loads(CORPUS.read_text(encoding='utf-8'))['entries']
