"""
The built-in packs as their own source (ADR-0038 D18): what a script still has
to do for `packs/folo/` once it is edited by hand instead of generated from
web/studio.js. Until then scripts/build_packs.py writes `packs/`, and this
gives the same manifests, byte for byte (tests/test_packs_script.py).

    uv run python scripts/packs.py check   # fail when packs/ is not what it should be
    uv run python scripts/packs.py stamp   # rewrite items and manifests after an edit

`stamp` writes every item clamped and in the packs' form, and lists it with its
hash in its pack's manifest. It leaves the version alone: a change to a pack's
items raises it by hand (D17).

`check` also finds what stamping can't put right: a missing pack or manifest, a
file that belongs to no pack, a lost alias (D19) and a licence that the clean-room
gate (docs/specs/effects/README.md, D24) doesn't allow.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path
from typing import Any, cast

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'source'))

from folo_source.contracts import clamp  # noqa: E402

PACKS = ROOT / 'packs'
ALIASES = 'aliases.json'
MANIFEST = 'folo-pack.json'
# The folders the built-in packs have, in the manifest's order, and what their files are
FOLDERS = {'palettes': 'PaletteItem', 'reactions': 'ReactionItem', 'scenes': 'SceneItem'}
# The packs embedded in the node (D17), and whether each holds LedFx-inspired scenes
BUILT_IN = {'folo/core': False, 'folo/genres': False, 'folo/effects': True}
# The table of what has to be rewritten clean-room, one row an item, its status last
GATE = ROOT / 'docs' / 'specs' / 'effects' / 'README.md'
GATE_ROW = re.compile(r'^\| `[a-z0-9-]+` \|.*\| (?P<status>[a-z]+) \|\s*$', re.MULTILINE)
# The studio's ids of its built-ins: the alias table never loses one (D19)
GENRES = (
    'ambient',
    'classical',
    'dnb',
    'dubstep',
    'edm',
    'hiphop',
    'jazz',
    'lofi',
    'metal',
    'pop',
    'rnb',
    'rock',
    'techno',
    'trap',
)
EFFECTS = (
    'alternating-flicker',
    'ambient-zones',
    'bass-burst',
    'bass-vs-treble',
    'beat-sync',
    'breathing',
    'collide',
    'color-drift',
    'equalizer-bands',
    'half-time-pulse',
    'ledfx-bands',
    'ledfx-bar',
    'ledfx-blade-power',
    'ledfx-blocks',
    'ledfx-energy',
    'ledfx-equalizer',
    'ledfx-fire',
    'ledfx-lava-lamp',
    'ledfx-marching',
    'ledfx-multicolor-bar',
    'ledfx-power',
    'ledfx-rain',
    'ledfx-scan',
    'ledfx-scan-multi',
    'ledfx-scroll',
    'ledfx-spotlight',
    'ledfx-strobe',
    'ledfx-wavelength',
    'mirror-spectrum',
    'starfield',
    'strobe-sparkle',
    'vu-meter',
)
STUDIO_IDS = [f'genre:{item}' for item in GENRES] + [f'fx:{item}' for item in EFFECTS]
STAMP_FIXES = 'is out of date'

Json = Any


def read(path: Path) -> Json:
    return json.loads(path.read_text(encoding='utf-8'))


def dumps(document: Json) -> bytes:
    """How every file is written: indented UTF-8 JSON with a final newline."""
    return (json.dumps(document, indent=2, ensure_ascii=False) + '\n').encode('utf-8')


def _in_order(ids: list[str], before: list[str]) -> list[str]:
    """`ids` once each, in the order the manifest has them, with new ones at the end."""
    return [i for i in dict.fromkeys(before) if i in ids] + sorted(set(ids) - set(before))


def stamped(folder: Path) -> dict[str, bytes]:
    """The files of the pack in `folder`, by path below it, as they should be."""
    files: dict[str, bytes] = {}
    before = read(folder / MANIFEST)
    contents: dict[str, list[str]] = {}
    for kind, definition in FOLDERS.items():
        ids: list[str] = []
        for path in sorted((folder / kind).glob('*.json')):
            item = clamp.clamp(definition, read(path))
            if item['id'] != path.stem:
                raise ValueError(f'{path}: its id is {item["id"]!r}, not the name of the file')
            ids.append(item['id'])
            files[f'{kind}/{path.name}'] = dumps(item)
        if ids:
            contents[kind] = _in_order(ids, before.get('contents', {}).get(kind, []))
    hashes = {path: hashlib.sha256(data).hexdigest() for path, data in sorted(files.items())}
    manifest = {**before, 'contents': contents, 'files': hashes}
    files[MANIFEST] = dumps(clamp.clamp('PackManifest', manifest))
    return files


def pack_folders(packs: Path) -> list[Path]:
    """The built-in packs that are there with their manifest."""
    return sorted(packs / name for name in BUILT_IN if (packs / name / MANIFEST).is_file())


def gate_open(readme: Path = GATE) -> bool:
    """Whether an item is still to be rewritten clean-room; a table without rows counts as open."""
    statuses = [row['status'] for row in GATE_ROW.finditer(readme.read_text(encoding='utf-8'))]
    return not statuses or any(status != 'rewritten' for status in statuses)


def licences(pack_id: str, still_open: bool) -> tuple[str, ...]:
    """
    What the pack may be licensed as (D17): MIT, but never while it holds ports that
    the gate still lists. Once the gate is clear the pack goes back to MIT; GPL-3.0
    stays allowed, so that changing it is a decision of its own.
    """
    if not BUILT_IN[pack_id]:
        return ('MIT',)
    return ('GPL-3.0',) if still_open else ('MIT', 'GPL-3.0')


def stamp(packs: Path = PACKS) -> list[Path]:
    """Rewrites what differs from stamped(), and returns those files."""
    written: list[Path] = []
    for folder in pack_folders(packs):
        for name, data in stamped(folder).items():
            path = folder / name
            if path.read_bytes() != data:
                path.write_bytes(data)
                written.append(path)
    return written


def _references(packs: Path) -> set[str]:
    """Every scene of the built-in packs, as `author/pack:item`."""
    return {
        f'{name}:{path.stem}'
        for name in BUILT_IN
        for path in (packs / name / 'scenes').glob('*.json')
    }


def _pack_problems(folder: Path, pack_id: str, known: set[str], still_open: bool) -> list[str]:
    """What is wrong with one pack that is there."""
    try:
        files = stamped(folder)
    except ValueError as error:
        return [f'{pack_id}: {error}']
    found: list[str] = []
    manifest = read(folder / MANIFEST)
    if manifest.get('id') != pack_id:
        found.append(f'{pack_id}: its manifest says {manifest.get("id")}')
    allowed, licence = licences(pack_id, still_open), manifest.get('license')
    if licence not in allowed:
        found.append(f'{pack_id}: licensed {licence}, not {" or ".join(allowed)}')
    for path in sorted(p for p in folder.rglob('*') if p.is_file()):
        name = path.relative_to(folder).as_posix()
        if name not in files:
            found.append(f'{pack_id}: unexpected file {name}')
        elif path.read_bytes() != files[name]:
            found.append(f'{pack_id}: {name} {STAMP_FIXES}')
    for category in manifest.get('categories', []):
        for item in category.get('items', []):
            if item not in known:
                found.append(f'{pack_id}: category {category.get("id")} names {item}')
    return found


def _alias_problems(packs: Path, known: set[str]) -> list[str]:
    if not (packs / ALIASES).is_file():
        return [f'{ALIASES} is missing']
    try:
        aliases = read(packs / ALIASES)
    except ValueError as error:
        return [f'{ALIASES}: {error}']
    if not isinstance(aliases, dict):
        return [f'{ALIASES} is not a table']
    aliases = cast(dict[str, Json], aliases)
    found = [f'{ALIASES}: {alias} is gone' for alias in STUDIO_IDS if alias not in aliases]
    return found + [
        f'{ALIASES}: {a} names {item}' for a, item in aliases.items() if item not in known
    ]


def problems(packs: Path = PACKS, still_open: bool | None = None) -> list[str]:
    """
    What `check` finds: missing packs, files stamp() would write, strays, licences,
    lost aliases and references to nothing. `still_open`: the clean-room gate, as the
    effect specifications have it unless given.
    """
    still_open = gate_open() if still_open is None else still_open
    found: list[str] = []
    known = _references(packs)
    for pack_id in BUILT_IN:
        folder = packs / pack_id
        if not folder.is_dir():
            found.append(f'{pack_id}: the pack is missing')
        elif not (folder / MANIFEST).is_file():
            found.append(f'{pack_id}: {MANIFEST} is missing')
        else:
            found += _pack_problems(folder, pack_id, known, still_open)
    for path in sorted(p for p in packs.rglob('*') if p.is_file()):
        name = path.relative_to(packs).as_posix()
        if name != ALIASES and not name.startswith(tuple(f'{pack_id}/' for pack_id in BUILT_IN)):
            found.append(f'unexpected file {name}')
    return found + _alias_problems(packs, known)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description='The built-in packs as their own source')
    parser.add_argument('command', choices=['check', 'stamp'])
    if parser.parse_args(argv).command == 'stamp':
        try:
            for path in stamp():
                print(f'wrote {path.relative_to(ROOT).as_posix()}')
        except ValueError as error:
            print(f'nothing more was stamped: {error}')
            return 1
    found = problems()
    if found:
        print('\n'.join(found))
        if any(problem.endswith(STAMP_FIXES) for problem in found):
            print('`uv run python scripts/packs.py stamp` brings what is out of date up to date')
        return 1
    print('packs/ is consistent')
    return 0


if __name__ == '__main__':
    sys.exit(main())
