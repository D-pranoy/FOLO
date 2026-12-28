"""
The studio's configuration (studio.json, version 1): segments that map a
frequency range of the audio to a range of leds. sanitize_config() makes any
file complete and valid. It is what the migration reads a studio.json with
(folo_source.migration.migrate) and the reference for the clamp corpus
(RB-03). The studio that saves the file is folo_source.legacy.store.
"""

import math
import re
import uuid
from typing import Any

HEX_COLOR = re.compile(r'^#[0-9a-fA-F]{6}$')

# The last six move by themselves, after LedFx effects (see effects/visualizers.py)
MODES = ('fill', 'pulse', 'spectrum', 'shift', 'scroll', 'drops', 'scan', 'wipe', 'flow', 'fire')
DIRECTIONS = ('forward', 'reverse', 'center', 'edges')
# level: threshold and ceiling are dB levels of the band.
# hits: they are dB above the band's recent average, so the segment reacts to
# sudden peaks whatever the song's volume.
# beat: the segment flashes on the beats the studio finds in the music (every
# `beats` beats, aligned to the bar), as bright as the band's level puts it
# between threshold and ceiling (dB levels, like level).
TRIGGERS = ('level', 'hits', 'beat')
BEAT_DIVISIONS = (0.5, 1.0, 2.0, 4.0)
HITS_MAX_DB = 40.0
MAX_BEAT_OFFSET = 200.0  # ms the beats can be moved earlier (+) or later (-)
# Audio reactiveness. on: the segments follow the audio. off: the leds show
# the ambient light. auto: reactive while sound plays, the ambient light after
# `idle_after` seconds of silence.
REACTIVE_MODES = ('on', 'auto', 'off')
AMBIENT_STYLES = ('solid', 'breathe')
MAX_IDLE_AFTER = 600.0
MAX_GAIN = 24.0  # input gain trim, dB either way

MIN_HZ = 10.0
MAX_HZ = 24000.0
MIN_DB = -120.0
MAX_SPEED = 2000.0  # leds per second of the moving modes
MAX_SEGMENTS = 64
MAX_LANES = 16  # rows of the web UI's LED track
MAX_LEDS = 2000
MAX_PRESETS = 60
MAX_TAGS = 16
MAX_TAG_LENGTH = 24


def _section(cfg: dict[str, Any], key: str) -> dict[str, Any]:
    """cfg[key] when it's a dict, else an empty one."""
    value = cfg.get(key)
    return value if isinstance(value, dict) else {}


def _list(cfg: dict[str, Any], key: str) -> list[Any]:
    """cfg[key] when it's a list, else an empty one."""
    value = cfg.get(key)
    return value if isinstance(value, list) else []


def _float(value, default, lo, hi):
    try:
        number = float(value)
    except (TypeError, ValueError, OverflowError):  # OverflowError: an int too big for a float
        return default
    if not math.isfinite(number):
        return default
    return max(lo, min(hi, number))


def _int(value, default, lo, hi):
    return round(_float(value, default, lo, hi))


def _color(value, default):
    if isinstance(value, str) and HEX_COLOR.match(value):
        return value.upper()
    return default


def new_id():
    return uuid.uuid4().hex[:8]


def sanitize_segment(seg: Any, led_count: int) -> dict[str, Any]:
    last = max(0, led_count - 1)
    start = _int(seg.get('start'), 0, 0, last)
    end = _int(seg.get('end'), last, 0, last)
    if end < start:
        start, end = end, start

    freq_lo = _float(seg.get('freq_lo'), 60.0, MIN_HZ, MAX_HZ)
    freq_hi = _float(seg.get('freq_hi'), 250.0, MIN_HZ, MAX_HZ)
    if freq_hi < freq_lo:
        freq_lo, freq_hi = freq_hi, freq_lo
    if freq_hi < freq_lo * 1.01:
        freq_hi = min(MAX_HZ, freq_lo * 1.01)
        freq_lo = freq_hi / 1.01

    trigger = seg.get('trigger')
    trigger = trigger if trigger in TRIGGERS else 'level'
    if trigger == 'hits':
        threshold = _float(seg.get('threshold'), 3.0, 0.0, HITS_MAX_DB - 1.0)
        ceiling = _float(seg.get('ceiling'), 10.0, 1.0, HITS_MAX_DB)
    else:
        threshold = _float(seg.get('threshold'), -60.0, MIN_DB, -1.0)
        ceiling = _float(seg.get('ceiling'), -25.0, MIN_DB + 1.0, 0.0)
    if ceiling < threshold + 1.0:
        ceiling = threshold + 1.0

    palette = seg.get('palette') or []
    if not isinstance(palette, (list, dict, str)):  # true or a number: nothing to read
        palette = []
    palette = [_color(c, None) for c in palette]
    palette = [c for c in palette if c][:16]

    mode = seg.get('mode')
    direction = seg.get('direction')
    beats = _float(seg.get('beats'), 1.0, 0.0, 16.0)

    return {
        'id': _id(seg.get('id'), 32),
        'name': str(seg.get('name') or 'Segment')[:40],
        'enabled': bool(seg.get('enabled', True)),
        'solo': bool(seg.get('solo', False)),
        'start': start,
        'end': end,
        'freq_lo': round(freq_lo, 2),
        'freq_hi': round(freq_hi, 2),
        'trigger': trigger,
        # beat trigger: flash every this many beats (half, one, two or a bar)
        'beats': beats if beats in BEAT_DIVISIONS else 1.0,
        'threshold': round(threshold, 1),
        'ceiling': round(ceiling, 1),
        'gain': _float(seg.get('gain'), 1.0, 0.1, 8.0),
        'curve': _float(seg.get('curve'), 1.0, 0.2, 5.0),
        'attack': _float(seg.get('attack'), 15.0, 0.0, 2000.0),
        'release': _float(seg.get('release'), 200.0, 0.0, 5000.0),
        'floor': _float(seg.get('floor'), 0.0, 0.0, 1.0),
        'mode': mode if mode in MODES else 'fill',
        'direction': direction if direction in DIRECTIONS else 'forward',
        'peak': bool(seg.get('peak', False)),
        # moving modes: speed in leds/second, width in percent of the segment
        'speed': _float(seg.get('speed'), 120.0, 0.0, MAX_SPEED),
        'width': _float(seg.get('width'), 20.0, 1.0, 100.0),
        'palette': palette or ['#FFFFFF'],
        # row on the web UI's LED track, -1 to place it automatically
        'lane': _int(seg.get('lane'), -1, -1, MAX_LANES - 1),
    }


def sanitize_config(cfg: Any, led_count: Any = None) -> dict[str, Any]:
    """
    Returns a complete, valid config. led_count overrides the stored count.
    """
    if not isinstance(cfg, dict):
        cfg = {}
    if led_count is None:
        led_count = cfg.get('led_count')
    led_count = _int(led_count, 150, 1, MAX_LEDS)

    audio = _section(cfg, 'audio')
    hyperion = _section(cfg, 'hyperion')
    ambient = _section(cfg, 'ambient')
    beat = _section(cfg, 'beat')
    playing = _section(cfg, 'now_playing')
    segments = _list(cfg, 'segments')

    clean = _sanitize_segments(segments, led_count)

    presets = _list(cfg, 'presets')
    presets = [sanitize_preset(p) for p in presets[:MAX_PRESETS] if isinstance(p, dict)]
    preset_ids = set()
    for preset in presets:
        if preset['id'] in preset_ids:
            preset['id'] = new_id()
        preset_ids.add(preset['id'])

    return {
        'version': 1,
        'led_count': led_count,
        'audio': {
            # 'default' (the default output), an output's name (its loopback)
            # or 'in:' and an input's name
            'device': str(audio.get('device') or 'default')[:300],
            # an app's exe file name: capture only that app, or everything
            # except it (app_mode), whatever output it plays on
            'app': str(audio.get('app') or '').strip().lower()[:260].rstrip(),
            'app_mode': 'except' if audio.get('app_mode') == 'except' else 'only',
            # dB added to the analysis, by hand and (auto_level) to keep the
            # music near the level the presets were tuned on
            'gain': round(_float(audio.get('gain'), 0.0, -MAX_GAIN, MAX_GAIN), 1),
            'auto_level': bool(audio.get('auto_level', False)),
        },
        'hyperion': {
            'enabled': bool(hyperion.get('enabled', True)),
            'host': str(hyperion.get('host') or 'localhost')[:255],
            'port': _int(hyperion.get('port'), 19444, 1, 65535),
            'priority': _int(hyperion.get('priority'), 100, 1, 253),
            'fps': _int(hyperion.get('fps'), 40, 5, 60),
        },
        'master': _float(cfg.get('master'), 1.0, 0.0, 1.0),
        'background': _color(cfg.get('background'), '#000000'),
        'reactive': cfg.get('reactive') if cfg.get('reactive') in REACTIVE_MODES else 'on',
        'ambient': {
            'color': _color(ambient.get('color'), '#4B00FF'),
            'style': ambient.get('style') if ambient.get('style') in AMBIENT_STYLES else 'solid',
            # output scale like `master` (the UI's slider is perceptual)
            'level': _float(ambient.get('level'), 0.35, 0.0, 1.0),
            # seconds of silence before auto switches to the ambient light
            'idle_after': _float(ambient.get('idle_after'), 5.0, 1.0, MAX_IDLE_AFTER),
        },
        'beat': {
            # ms the beat triggers fire before (+) or after (-) the beat is
            # heard in the captured audio, to make up for the leds' delay
            'offset': round(_float(beat.get('offset'), 0.0, -MAX_BEAT_OFFSET, MAX_BEAT_OFFSET)),
        },
        'now_playing': {
            # follow Windows' media sessions (see now_playing)
            'enabled': bool(playing.get('enabled', True)),
            # the segments take their colors from the album art
            'cover_colors': bool(playing.get('cover_colors', False)),
            # in auto, the ambient light comes on as soon as the music is paused
            'pause_ambient': bool(playing.get('pause_ambient', True)),
        },
        'segments': clean,
        'presets': presets,
        # id of a saved preset or a built-in one (built-ins live in the web UI)
        'default_preset': str(cfg.get('default_preset') or '')[:64],
    }


def _id(value, limit):
    """The id cut to `limit`, or a new one for none, `.` or `..` (HTTP paths drop those)."""
    text = str(value or '')[:limit]
    return new_id() if text in ('', '.', '..') else text


def _sanitize_segments(segments, led_count):
    seen = set()
    clean = []
    for seg in segments[:MAX_SEGMENTS]:
        if not isinstance(seg, dict):
            continue
        seg = sanitize_segment(seg, led_count)
        if seg['id'] in seen:
            seg['id'] = new_id()
        seen.add(seg['id'])
        clean.append(seg)
    return clean


def sanitize_tags(tags):
    """
    Up to MAX_TAGS distinct, trimmed tags (case-insensitive duplicates dropped).
    """
    clean = []
    seen = set()
    for tag in tags if isinstance(tags, list) else []:
        if not isinstance(tag, str):
            continue
        tag = ' '.join(tag.split())[:MAX_TAG_LENGTH].rstrip()
        if tag and tag.lower() not in seen:
            seen.add(tag.lower())
            clean.append(tag)
    return clean[:MAX_TAGS]


def sanitize_preset(preset):
    """
    A saved preset: segments for the led count it was made with, plus tags.
    """
    led_count = _int(preset.get('led_count'), 150, 1, MAX_LEDS)
    segments = preset.get('segments') if isinstance(preset.get('segments'), list) else []
    return {
        'id': _id(preset.get('id'), 64),
        # Cut, then trimmed again: a cut before a space would change on the next save
        'name': str(preset.get('name') or '').strip()[:40].rstrip() or 'My preset',
        'desc': str(preset.get('desc') or '')[:200],
        'tags': sanitize_tags(preset.get('tags')),
        'led_count': led_count,
        'segments': _sanitize_segments(segments, led_count),
    }


def default_config(led_count: int) -> dict[str, Any]:
    """
    Bass, mids and highs over thirds of the strip.
    """
    third = max(1, led_count // 3)
    segments = [
        {
            'name': 'Bass',
            'start': 0,
            'end': third - 1,
            'freq_lo': 25,
            'freq_hi': 160,
            'threshold': -50,
            'ceiling': -15,
            'mode': 'fill',
            'direction': 'center',
            'peak': True,
            'attack': 10,
            'release': 250,
            'palette': ['#0033CC', '#000080', '#4B00FF'],
        },
        {
            'name': 'Mids',
            'start': third,
            'end': 2 * third - 1,
            'freq_lo': 160,
            'freq_hi': 2000,
            'threshold': -55,
            'ceiling': -25,
            'mode': 'pulse',
            'attack': 20,
            'release': 300,
            'palette': ['#FF3399', '#FF00FF', '#800080'],
        },
        {
            'name': 'Highs',
            'start': 2 * third,
            'end': led_count - 1,
            'freq_lo': 2000,
            'freq_hi': 16000,
            'threshold': -72,
            'ceiling': -40,
            'mode': 'spectrum',
            'attack': 5,
            'release': 180,
            'palette': ['#800080', '#8F00FF', '#4B0082'],
        },
    ]
    return sanitize_config({'segments': segments}, led_count)
