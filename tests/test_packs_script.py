"""
scripts/packs.py keeps `packs/folo/` consistent when it is edited by hand
(ADR-0038 D18): it changes nothing in the packs scripts/build_packs.py wrote,
and an edited, added or removed item ends up in the manifest.
"""

from __future__ import annotations

import hashlib
import json
import shutil
from pathlib import Path
from typing import Any

import pytest

from scripts import packs

PALETTES = Path('folo') / 'core' / 'palettes'


@pytest.fixture
def copy(tmp_path: Path) -> Path:
    """The built-in packs in a folder the test may change."""
    return Path(shutil.copytree(packs.PACKS, tmp_path / 'packs'))


def manifest(folder: Path) -> dict[str, Any]:
    return json.loads((folder / 'folo' / 'core' / packs.MANIFEST).read_text(encoding='utf-8'))


def test_the_generated_packs_are_consistent_and_stay_as_they_are(copy: Path) -> None:
    assert packs.problems(copy) == []
    assert packs.stamp(copy) == []


def test_an_edited_item_is_found_and_stamped(copy: Path) -> None:
    path = copy / PALETTES / 'ocean.json'
    item = json.loads(path.read_text(encoding='utf-8'))
    item['name'] = 'Deep ocean'
    path.write_text(json.dumps(item), encoding='utf-8')  # not in the packs' form either
    assert packs.problems(copy) == [
        'folo/core: folo-pack.json is out of date',
        'folo/core: palettes/ocean.json is out of date',
    ]
    before = manifest(copy)
    assert packs.stamp(copy) == [path, copy / 'folo' / 'core' / packs.MANIFEST]
    assert packs.problems(copy) == []
    after = manifest(copy)
    sha = hashlib.sha256(path.read_bytes()).hexdigest()
    assert after == {**before, 'files': {**before['files'], 'palettes/ocean.json': sha}}


def test_added_and_removed_items_follow_in_the_manifest(copy: Path) -> None:
    ocean = copy / PALETTES / 'ocean.json'
    item = json.loads(ocean.read_text(encoding='utf-8'))
    ocean.unlink()
    (copy / PALETTES / 'a-new-one.json').write_bytes(packs.dumps({**item, 'id': 'a-new-one'}))
    before = manifest(copy)['contents']['palettes']
    packs.stamp(copy)
    after = manifest(copy)
    assert after['contents']['palettes'] == [i for i in before if i != 'ocean'] + ['a-new-one']
    assert 'palettes/ocean.json' not in after['files']
    assert 'palettes/a-new-one.json' in after['files']
    assert packs.problems(copy) == []


def test_an_id_that_is_not_the_name_of_its_file_is_refused(copy: Path) -> None:
    ocean = copy / PALETTES / 'ocean.json'
    ocean.rename(ocean.with_name('sea.json'))
    with pytest.raises(ValueError, match='not the name of the file'):
        packs.stamp(copy)


def test_strays_and_references_to_nothing_are_found(copy: Path) -> None:
    (copy / 'folo' / 'core' / 'notes.txt').write_text('stray', encoding='utf-8')
    (copy / 'folo' / 'genres' / 'scenes' / 'edm.json').unlink()
    packs.stamp(copy)
    found = packs.problems(copy)
    assert 'folo/core: unexpected file notes.txt' in found
    assert 'folo/core: category electronic names folo/genres:edm' in found
    assert 'aliases.json: genre:edm names folo/genres:edm' in found
