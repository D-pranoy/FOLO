"""
The LedFx-inspired scenes rewritten clean-room (RB-09 code change 8, ADR-0038
D23), each written from its specification in docs/specs/effects/ alone.

scripts/build_packs.py puts these in `packs/folo/effects` in place of what the
builders of web/studio.js make, and tests/golden_cases.py renders their
goldens. tests/test_rewritten_scenes.py compares them with the tables of the
specifications.

Add a scene here only from its specification, in a checkout without the code
and the scenes the gate names (docs/specs/effects/README.md).
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any

Json = Any

# The studio's eight colors (docs/specs/effects/ledfx-scenes.md, "Layers")
BLUE = '#0033CC'
NAVY = '#000080'
UV = '#4B00FF'
PINK = '#FF3399'
MAGENTA = '#FF00FF'
PURPLE = '#800080'
VIOLET = '#8F00FF'
INDIGO = '#4B0082'
ALL_EIGHT = (BLUE, NAVY, UV, PINK, MAGENTA, PURPLE, VIOLET, INDIGO)

# What a layer has unless its specification's table says otherwise
DEFAULTS: Json = {
    'beats': 1,
    'gain': 1,
    'curve': 1,
    'floor': 0,
    'speed': 120,
    'width': 20,
    'peak': False,
}


@dataclass(frozen=True)
class RewrittenScene:
    name: str
    description: str
    layers: tuple[Json, ...]  # bottom first


def layer(
    name: str,
    band: tuple[float, float],
    trigger: str,
    levels: tuple[float, float],
    response: tuple[float, float],
    look: tuple[str, str],
    palette: tuple[str, ...],
    region: tuple[float, float] = (0, 1),
    **other: float,
) -> Json:
    """
    One row of a specification's table: the band in Hz, the levels (threshold,
    ceiling), the response (attack, release in ms) and the look (mode,
    direction). `region` is a part of the strip, 0 to 1.
    """
    return {
        **DEFAULTS,
        'name': name,
        'from': region[0],
        'to': region[1],
        'freq_lo': band[0],
        'freq_hi': band[1],
        'trigger': trigger,
        'threshold': levels[0],
        'ceiling': levels[1],
        'attack': response[0],
        'release': response[1],
        'mode': look[0],
        'direction': look[1],
        'palette': list(palette),
        'enabled': True,
        'solo': False,
        **other,
    }


def six_zones(direction: str) -> tuple[Json, ...]:
    """The six equal zones that Bands and Equalizer share (ledfx-bands.md)."""
    bands = (
        ((30, 84.52), (-50, -18), (BLUE, NAVY)),
        ((84.52, 238.11), (-54.4, -22.4), (NAVY, UV)),
        ((238.11, 670.82), (-58.8, -26.8), (UV, PINK)),
        ((670.82, 1889.88), (-63.2, -31.2), (PINK, MAGENTA)),
        ((1889.88, 5324.3), (-67.6, -35.6), (MAGENTA, PURPLE)),
        ((5324.3, 15000), (-72, -40), (PURPLE, VIOLET)),
    )
    return tuple(
        layer(
            f'Band {i + 1}',
            band,
            'level',
            levels,
            (0, 150),
            ('fill', direction),
            palette,
            region=(i / 6, (i + 1) / 6),
        )
        for i, (band, levels, palette) in enumerate(bands)
    )


# By item id in `folo/effects`
SCENES: dict[str, RewrittenScene] = {
    'ledfx-energy': RewrittenScene(
        name='Energy',
        description='Lows, mids and highs as three bars growing from the middle of the strip.',
        layers=(
            layer(
                'Lows',
                (30, 250),
                'level',
                (-48, -14),
                (0, 90),
                ('fill', 'center'),
                (BLUE, NAVY, UV),
            ),
            layer(
                'Mids',
                (250, 3000),
                'level',
                (-52, -22),
                (0, 90),
                ('fill', 'center'),
                (PINK, MAGENTA, PURPLE),
            ),
            layer(
                'Highs',
                (3000, 10000),
                'level',
                (-64, -34),
                (0, 90),
                ('fill', 'center'),
                (PURPLE, VIOLET, INDIGO),
            ),
        ),
    ),
    'ledfx-wavelength': RewrittenScene(
        name='Wavelength',
        description='A spectrum along the strip, lows at the start and highs at the end.',
        layers=(
            layer(
                'Spectrum',
                (30, 15000),
                'level',
                (-70, -28),
                (0, 200),
                ('spectrum', 'forward'),
                ALL_EIGHT,
            ),
        ),
    ),
    'ledfx-rain': RewrittenScene(
        name='Rain',
        description='Ripples spread from random cells on each onset, a color pair per band.',
        layers=(
            layer(
                'Low drops',
                (30, 250),
                'hits',
                (3, 11),
                (0, 500),
                ('drops', 'forward'),
                (BLUE, UV),
                speed=40,
                width=4,
            ),
            layer(
                'Mid drops',
                (250, 3000),
                'hits',
                (3, 11),
                (0, 450),
                ('drops', 'forward'),
                (PINK, MAGENTA),
                speed=30,
                width=3,
            ),
            layer(
                'High drops',
                (3000, 10000),
                'hits',
                (4, 13),
                (0, 350),
                ('drops', 'forward'),
                (VIOLET, PURPLE),
                speed=20,
                width=2,
            ),
        ),
    ),
    'ledfx-strobe': RewrittenScene(
        name='Strobe',
        description='The strip flashes a new color on each low onset; high ones spark pink.',
        layers=(
            layer(
                'Flash',
                (25, 150),
                'hits',
                (3, 11),
                (0, 60),
                ('wipe', 'center'),
                ALL_EIGHT,
                speed=2000,
                width=100,
            ),
            layer(
                'Sparks',
                (2000, 10000),
                'hits',
                (4, 13),
                (0, 60),
                ('drops', 'forward'),
                (PINK, MAGENTA),
                speed=0,
                width=3,
            ),
        ),
    ),
    'ledfx-blade-power': RewrittenScene(
        name='Blade Power+',
        description='One bar that grows with the bass, all eight colors along its length.',
        layers=(
            layer(
                'Bass bar',
                (30, 250),
                'level',
                (-48, -14),
                (0, 90),
                ('fill', 'forward'),
                ALL_EIGHT,
            ),
        ),
    ),
    'ledfx-bar': RewrittenScene(
        name='Bar',
        description='On each beat a bar in the next color crosses the strip and rests at its end.',
        layers=(
            layer(
                'Beat wipe',
                (80, 120),
                'beat',
                (-70, -25),
                (0, 400),
                ('wipe', 'forward'),
                ALL_EIGHT,
                floor=0.5,
                gain=1.5,
                speed=700,
                width=30,
            ),
        ),
    ),
    'ledfx-multicolor-bar': RewrittenScene(
        name='Multicolor bar',
        description='A lit strip; each beat wipes the next of eight colors across it.',
        layers=(
            layer(
                'Beat wipe',
                (30, 250),
                'beat',
                (-70, -28),
                (0, 400),
                ('wipe', 'forward'),
                ALL_EIGHT,
                floor=0.55,
                gain=1.2,
                speed=900,
                width=100,
            ),
        ),
    ),
    'ledfx-bands': RewrittenScene(
        name='Bands',
        description='Six zones from lows to highs, each a bar filling from its start.',
        layers=six_zones('forward'),
    ),
    'ledfx-equalizer': RewrittenScene(
        name='Equalizer',
        description='Six zones from lows to highs, each a bar growing from its middle.',
        layers=six_zones('center'),
    ),
    'ledfx-fire': RewrittenScene(
        name='Fire',
        description='Flames rise from the start of the strip, higher the louder the bass.',
        layers=(
            layer(
                'Flames',
                (30, 250),
                'level',
                (-48, -14),
                (30, 400),
                ('fire', 'forward'),
                (NAVY, UV, VIOLET, MAGENTA, PINK),
                floor=0.25,
                speed=90,
                width=20,
            ),
        ),
    ),
    'ledfx-power': RewrittenScene(
        name='Power',
        description='A bass bar under a dimmer spectrum, with pink flashes on high hits.',
        layers=(
            layer(
                'Bass bar',
                (30, 250),
                'level',
                (-48, -14),
                (0, 200),
                ('fill', 'center'),
                (BLUE, NAVY, UV),
            ),
            layer(
                'Spectrum',
                (30, 15000),
                'level',
                (-72, -32),
                (0, 250),
                ('spectrum', 'center'),
                ALL_EIGHT,
                gain=0.5,
            ),
            layer(
                'High flashes',
                (2000, 10000),
                'hits',
                (3, 12),
                (0, 90),
                ('spectrum', 'forward'),
                (PINK, MAGENTA, PINK),
                curve=1.5,
            ),
        ),
    ),
    'ledfx-blocks': RewrittenScene(
        name='Blocks',
        description='A spectrum in four flat color blocks, one per quarter of the strip.',
        layers=(
            layer(
                'Block 1',
                (30, 142),
                'level',
                (-68, -28),
                (0, 180),
                ('spectrum', 'forward'),
                (BLUE,),
                region=(0, 0.25),
            ),
            layer(
                'Block 2',
                (142, 671),
                'level',
                (-72, -32),
                (0, 180),
                ('spectrum', 'forward'),
                (UV,),
                region=(0.25, 0.5),
            ),
            layer(
                'Block 3',
                (671, 3170),
                'level',
                (-76, -36),
                (0, 180),
                ('spectrum', 'forward'),
                (MAGENTA,),
                region=(0.5, 0.75),
            ),
            layer(
                'Block 4',
                (3170, 15000),
                'level',
                (-80, -40),
                (0, 180),
                ('spectrum', 'forward'),
                (PINK,),
                region=(0.75, 1),
            ),
        ),
    ),
    'ledfx-scroll': RewrittenScene(
        name='Scroll',
        description='Color streams from the middle to both ends and fades, a shade per band.',
        layers=(
            layer(
                'Lows',
                (30, 250),
                'level',
                (-48, -14),
                (0, 40),
                ('scroll', 'center'),
                (NAVY, BLUE, UV),
                curve=2,
                speed=180,
                width=100,
            ),
            layer(
                'Mids',
                (250, 3000),
                'level',
                (-52, -22),
                (0, 40),
                ('scroll', 'center'),
                (PURPLE, MAGENTA, PINK),
                curve=2,
                speed=180,
                width=100,
            ),
            layer(
                'Highs',
                (3000, 10000),
                'level',
                (-64, -34),
                (0, 40),
                ('scroll', 'center'),
                (INDIGO, PURPLE, VIOLET),
                curve=2,
                speed=180,
                width=100,
            ),
        ),
    ),
    'ledfx-scan': RewrittenScene(
        name='Scan',
        description='An eye bounces from end to end over a dim glow, faster with the lows.',
        layers=(
            layer(
                'Eye',
                (30, 250),
                'level',
                (-48, -14),
                (0, 250),
                ('scan', 'forward'),
                ALL_EIGHT,
                floor=0.15,
                speed=500,
                width=20,
            ),
        ),
    ),
    'ledfx-scan-multi': RewrittenScene(
        name='Scan multi',
        description='Three eyes bounce along the strip, one each for lows, mids and highs.',
        layers=(
            layer(
                'Lows eye',
                (30, 250),
                'level',
                (-48, -14),
                (0, 250),
                ('scan', 'forward'),
                (BLUE, NAVY, UV),
                floor=0.1,
                speed=450,
                width=15,
            ),
            layer(
                'Mids eye',
                (250, 3000),
                'level',
                (-52, -22),
                (0, 250),
                ('scan', 'forward'),
                (PINK, MAGENTA, PURPLE),
                floor=0.1,
                speed=400,
                width=12,
            ),
            layer(
                'Highs eye',
                (3000, 10000),
                'level',
                (-64, -34),
                (0, 250),
                ('scan', 'forward'),
                (PURPLE, VIOLET, INDIGO),
                floor=0.1,
                speed=350,
                width=10,
            ),
        ),
    ),
    'ledfx-spotlight': RewrittenScene(
        name='Spotlight',
        description='Still spots appear at random places on onsets and fade out.',
        layers=(
            layer(
                'Low spots',
                (30, 250),
                'hits',
                (2, 10),
                (0, 700),
                ('drops', 'forward'),
                ALL_EIGHT,
                speed=0,
                width=8,
            ),
            layer(
                'High spots',
                (2000, 10000),
                'hits',
                (3, 12),
                (0, 500),
                ('drops', 'forward'),
                (PINK, MAGENTA, VIOLET),
                speed=0,
                width=5,
            ),
        ),
    ),
    'ledfx-lava-lamp': RewrittenScene(
        name='Lava lamp',
        description='Large soft blobs of color drift slowly along, brighter with the lows.',
        layers=(
            layer(
                'Blobs',
                (30, 250),
                'level',
                (-48, -14),
                (150, 900),
                ('flow', 'forward'),
                ALL_EIGHT,
                floor=0.4,
                speed=12,
                width=40,
            ),
        ),
    ),
    'ledfx-marching': RewrittenScene(
        name='Marching',
        description='Short blobs of color march along, faster and brighter with the lows.',
        layers=(
            layer(
                'Blobs',
                (30, 250),
                'level',
                (-48, -14),
                (0, 250),
                ('flow', 'forward'),
                ALL_EIGHT,
                floor=0.25,
                speed=45,
                width=8,
            ),
        ),
    ),
}
