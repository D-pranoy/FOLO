"""
The built-in packs as their own source (ADR-0038 D18): what a script still has
to do for `packs/folo/` once it is edited by hand instead of generated from
web/studio.js. Until then scripts/build_packs.py writes `packs/`, and this
gives the same manifests, byte for byte (tests/test_packs_script.py).

    uv run python scripts/packs.py check   # fail when packs/ is not consistent
    uv run python scripts/packs.py stamp   # rewrite items and manifests after an edit

`stamp` writes every item clamped and in the packs' form, and lists it with its
hash in its pack's manifest. It leaves the version alone: a change to a pack's
items raises it by hand (D17).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'source'))

from folo_source.contracts import clamp  # noqa: E402

PACKS = ROOT / 'packs'
ALIASES = 'aliases.json'
MANIFEST = 'folo-pack.json'
# The folders the built-in packs have, in the manifest's order, and what their files are
FOLDERS = {'palettes': 'PaletteItem', 'reactions': 'ReactionItem', 'scenes': 'SceneItem'}

Json = Any


def read(path: Path) -> Json:
    return json.loads(path.read_text(encoding='utf-8'))


def dumps(document: Json) -> bytes:
    """How every file is written: indented UTF-8 JSON with a final newline."""
    return (json.dumps(document, indent=2, ensure_ascii=False) + '\n').encode('utf-8')


def _in_order(ids: list[str], before: list[str]) -> list[str]:
    """`ids` in the order the manifest has them, with new ones at the end."""
    return [i for i in before if i in ids] + sorted(set(ids) - set(before))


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
    return sorted(path.parent for path in packs.glob(f'*/*/{MANIFEST}'))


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
    """Every scene of the packs, as `author/pack:item`."""
    return {
        f'{folder.relative_to(packs).as_posix()}:{path.stem}'
        for folder in pack_folders(packs)
        for path in (folder / 'scenes').glob('*.json')
    }


def problems(packs: Path = PACKS) -> list[str]:
    """What `check` finds: files stamp() would write, strays and references to nothing."""
    found: list[str] = []
    known = _references(packs)
    for folder in pack_folders(packs):
        files = stamped(folder)
        manifest = read(folder / MANIFEST)
        pack_id = folder.relative_to(packs).as_posix()
        if manifest['id'] != pack_id:
            found.append(f'{pack_id}: its manifest says {manifest["id"]}')
        for path in sorted(p for p in folder.rglob('*') if p.is_file()):
            name = path.relative_to(folder).as_posix()
            if name not in files:
                found.append(f'{pack_id}: unexpected file {name}')
            elif path.read_bytes() != files[name]:
                found.append(f'{pack_id}: {name} is out of date')
        for category in manifest.get('categories', []):
            for item in category['items']:
                if item not in known:
                    found.append(f'{pack_id}: category {category["id"]} names {item}')
    for alias, item in read(packs / ALIASES).items():
        if item not in known:
            found.append(f'{ALIASES}: {alias} names {item}')
    return found


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description='The built-in packs as their own source')
    parser.add_argument('command', choices=['check', 'stamp'])
    if parser.parse_args(argv).command == 'stamp':
        for path in stamp():
            print(f'wrote {path.relative_to(ROOT).as_posix()}')
    found = problems()
    if found:
        print('\n'.join(found))
        print('packs/ is not consistent: run `uv run python scripts/packs.py stamp`')
        return 1
    print('packs/ is consistent')
    return 0


if __name__ == '__main__':
    sys.exit(main())
