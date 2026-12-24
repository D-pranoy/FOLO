"""
scripts/packs.py keeps `packs/folo/` consistent when it is edited by hand
(ADR-0038 D18): it changes nothing in the packs scripts/build_packs.py wrote,
an edited, added or removed item ends up in the manifest, and what stamping can't
put right is found: missing packs and aliases, strays, and licences.
"""

from __future__ import annotations

import hashlib
import json
import shutil
from pathlib import Path
from typing import Any

import pytest

from scripts import packs
from tests.test_clean_room_gate import rows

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
    (problem,) = packs.problems(copy)
    assert problem.startswith('folo/core: ') and 'not the name of the file' in problem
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


def test_a_missing_pack_is_found(copy: Path) -> None:
    shutil.rmtree(copy / 'folo' / 'core')
    assert packs.problems(copy) == ['folo/core: the pack is missing']


def test_a_missing_manifest_is_found(copy: Path) -> None:
    (copy / 'folo' / 'core' / packs.MANIFEST).unlink()
    assert packs.problems(copy) == ['folo/core: folo-pack.json is missing']


@pytest.mark.parametrize('stray', ['notes.txt', 'folo/x.json', 'folo/extra/scenes/x.json'])
def test_a_file_outside_the_packs_is_found(copy: Path, stray: str) -> None:
    (copy / stray).parent.mkdir(parents=True, exist_ok=True)
    (copy / stray).write_text('{}', encoding='utf-8')
    assert packs.problems(copy) == [f'unexpected file {stray}']


def test_a_lost_alias_is_found_and_so_is_a_lost_table(copy: Path) -> None:
    path = copy / packs.ALIASES
    aliases = packs.read(path)
    assert sorted(packs.STUDIO_IDS) == sorted(aliases)
    del aliases['genre:edm']
    path.write_bytes(packs.dumps(aliases))
    assert packs.problems(copy) == ['aliases.json: genre:edm is gone']
    path.unlink()
    assert packs.problems(copy) == ['aliases.json is missing']


def relicense(copy: Path, pack: str, license_id: str) -> None:
    path = copy / pack / packs.MANIFEST
    path.write_bytes(packs.dumps({**packs.read(path), 'license': license_id}))


def test_the_effects_pack_is_not_mit_while_the_gate_is_open(copy: Path) -> None:
    relicense(copy, 'folo/effects', 'MIT')
    assert packs.problems(copy, still_open=True) == ['folo/effects: licensed MIT, not GPL-3.0']
    # Rewritten, it goes back to MIT; that it hasn't yet is no error
    assert packs.problems(copy, still_open=False) == []
    relicense(copy, 'folo/effects', 'GPL-3.0')
    assert packs.problems(copy, still_open=False) == []


@pytest.mark.parametrize('pack', ['folo/core', 'folo/genres'])
def test_the_other_packs_are_mit_whatever_the_gate_says(copy: Path, pack: str) -> None:
    relicense(copy, pack, 'GPL-3.0')
    for still_open in (True, False):
        found = packs.problems(copy, still_open=still_open)
        assert found == [f'{pack}: licensed GPL-3.0, not MIT']


def test_the_gate_is_the_one_the_release_checks(tmp_path: Path) -> None:
    assert packs.gate_open() == any(row['status'] != 'rewritten' for row in rows())
    readme = tmp_path / 'README.md'
    text = packs.GATE.read_text(encoding='utf-8')
    assert len(packs.GATE_ROW.findall(text)) == len(rows())
    for status in ('ported', 'specified'):
        text = text.replace(f'| {status} |', '| rewritten |')
    readme.write_text(text, encoding='utf-8')
    assert not packs.gate_open(readme)
    readme.write_text('no table', encoding='utf-8')
    assert packs.gate_open(readme)


def test_a_broken_manifest_or_table_is_a_problem_and_no_traceback(copy: Path) -> None:
    path = copy / 'folo' / 'core' / packs.MANIFEST
    whole = packs.read(path)
    del whole['license'], whole['categories'][1]['items']
    path.write_bytes(packs.dumps(whole))
    found = packs.problems(copy)
    assert found and all(problem.startswith('folo/core: ') for problem in found)
    assert any('licen' in problem for problem in found), found
    shutil.copy(packs.PACKS / 'folo' / 'core' / packs.MANIFEST, path)
    for broken in ('{"genre:edm": ', '[]'):
        (copy / packs.ALIASES).write_text(broken, encoding='utf-8')
        (problem,) = packs.problems(copy)
        assert problem.startswith('aliases.json')


def test_an_item_listed_twice_is_found_and_stamped(copy: Path) -> None:
    path = copy / 'folo' / 'core' / packs.MANIFEST
    whole = packs.read(path)
    whole['contents']['palettes'].append('ocean')
    path.write_bytes(packs.dumps(whole))
    assert packs.problems(copy) == ['folo/core: folo-pack.json is out of date']
    packs.stamp(copy)
    assert path.read_bytes() == (packs.PACKS / 'folo' / 'core' / packs.MANIFEST).read_bytes()
