"""
THIRD_PARTY_NOTICES (scripts/notices.py, RB-24 step 5): which crates and packages count as
distributed, what happens to a text that can't be read, and that the committed file agrees
with the lock files. CI's contracts job runs the full `check`.
"""

from __future__ import annotations

import json
import sys
import tomllib
from pathlib import Path
from typing import Any

import pytest

from scripts import notices
from scripts.notices import (
    ENGINE,
    LICENCES,
    NATIVE,
    RUST,
    RUST_STD,
    SYSTEMS,
    UI,
    Config,
    Finder,
    Matcher,
    Native,
    Notices,
    NoticesError,
    Part,
    Rust,
    Source,
    Sources,
    Wheel,
)

ROOT = Path(__file__).resolve().parent.parent
EVERYWHERE = tuple(SYSTEMS)
MIT = 'MIT License\n\nCopyright (c) 2026 Somebody'

TREE = """\
0folo-node v0.0.0 (/home/me/folo/crates/folo-node)
1folo-store v0.0.0 (/home/me/folo/crates/folo-store)
2serde v1.0.0
3serde_derive v1.0.0 (proc-macro)
4syn v3.0.0
5unicode-ident v1.0.0
1zip v9.0.0+spec
2serde v1.0.0 (*)

0folo-capture v0.0.0 (/home/me/folo/crates/folo-capture)
1clap v4.0.0

0xtask v0.0.0 (/home/me/folo/crates/xtask)
1typify v0.8.0
"""


def test_a_program_has_its_crates_and_macros_but_not_what_a_macro_needs() -> None:
    assert notices.tree_crates(TREE, ('folo-node', 'folo-capture')) == {
        ('serde', '1.0.0'),
        ('serde_derive', '1.0.0'),
        ('zip', '9.0.0+spec'),
        ('clap', '4.0.0'),
    }
    assert notices.tree_crates(TREE, ('folo-capture',)) == {('clap', '4.0.0')}


def test_a_crate_a_macro_needs_counts_when_a_program_needs_it_too() -> None:
    # `cargo tree` shows what a crate needs only the first time, here below the macro
    tree = (
        '0folo-node v0.0.0 (C:\\folo\\crates\\folo-node)\n1a-macro v1.0.0 (proc-macro)\n'
        '2quote v1.0.0\n3tokens v1.0.0\n1quote v1.0.0 (*)\n'
    )
    assert ('tokens', '1.0.0') in notices.tree_crates(tree, ('folo-node',))


def test_a_program_that_is_gone_is_an_error() -> None:
    with pytest.raises(NoticesError, match='folo-other'):
        notices.tree_crates(TREE, ('folo-node', 'folo-other'))


WORKSPACE = [
    {
        'name': crate,
        'version': '0.0.0',
        'source': None,
        'manifest_path': f'/home/me/folo/crates/{crate}/Cargo.toml',
        'targets': [{'name': program, 'kind': ['bin']}, {'name': crate, 'kind': ['lib']}],
    }
    for crate, program in (
        ('folo-node', 'folo'),
        ('folo-capture', 'folo-capture'),
        ('xtask', 'xtask'),
    )
]


def test_a_new_program_is_not_overlooked(tmp_path: Path) -> None:
    config = make_config()
    assert notices.program_problems(['folo', 'xtask'], config) == []
    assert notices.program_problems(['folo', 'xtask', 'folo-launcher'], config) == [
        'folo-launcher: neither shipped nor not_shipped in [programs] of notices.toml'
    ]
    assert notices.program_problems(['xtask'], config) == ['folo: in [programs], but not built']
    for file in ('packaging/folo-new.spec', 'shell/src-tauri/Cargo.toml'):
        (tmp_path / file).parent.mkdir(parents=True)
        (tmp_path / file).write_text('')
    assert notices.other_programs(tmp_path) == [
        'packaging/folo-new.spec',
        'shell/src-tauri/Cargo.toml',
    ]


def test_cargo_is_asked_for_every_system_and_gives_the_systems_of_a_crate() -> None:
    calls: list[list[str]] = []

    def call(command: list[str]) -> str:
        calls.append(command)
        if command[1] == 'metadata':
            package = {'name': 'clap', 'version': '4.0.0', 'source': 'registry'}
            package['manifest_path'] = '/reg/clap-4.0.0/C.toml'
            return json.dumps({'packages': [package, *WORKSPACE]})
        if command[0] == 'rustc':
            return '/toolchain\n'
        windows = any('windows' in argument for argument in command)
        if '--edges=normal,build' in command and windows:
            return TREE + '1[build-dependencies]\n1openssl-src v300.6.1+3.6.3\n'
        return TREE.replace('1clap', '1schannel v0.1.0\n1clap') if windows else TREE

    shipped = {'folo': EVERYWHERE, 'folo-capture': ('windows-x64', 'linux-x64', 'linux-arm64')}
    rust = notices.read_rust(shipped, ['openssl-src'], offline=True, call=call)
    assert rust.programs == ('folo', 'folo-capture', 'xtask')
    assert rust.crates['serde', '1.0.0'] == EVERYWHERE
    assert rust.crates['clap', '4.0.0'] == ('windows-x64', 'linux-x64', 'linux-arm64')
    assert rust.crates['schannel', '0.1.0'] == ('windows-x64',)
    assert rust.builds == {'openssl-src': ('300.6.1+3.6.3', ('windows-x64',))}
    assert rust.registry == Path('/reg')
    assert all('--offline' in command for command in calls if command[0] == 'cargo')


@pytest.mark.parametrize(
    ('expression', 'met'),
    [
        ('MIT', True),
        ('MIT/Apache-2.0', True),
        ('GPL-3.0 OR MIT', True),
        ('GPL-3.0 AND MIT', False),
        ('MIT OR GPL-3.0 AND GPL-2.0', True),
        ('(MIT OR GPL-3.0) AND GPL-2.0', False),
        ('Apache-2.0 WITH LLVM-exception', False),
        ('Apache-2.0', True),
    ],
)
def test_a_licence_expression_is_met_by_the_accepted_licences(expression: str, met: bool) -> None:
    assert notices.allowed(expression, ['MIT', 'Apache-2.0']) is met


@pytest.mark.parametrize('expression', ['', 'none stated', '(MIT', 'MIT OR', 'MIT)'])
def test_what_is_no_licence_expression_is_an_error(expression: str) -> None:
    with pytest.raises(NoticesError):
        notices.allowed(expression, ['MIT'])


def test_the_file_can_be_read_back() -> None:
    text = notices.clean('MIT\r\n\r\n| not a row |  \r\n### not a heading\r\n')
    known = Notices(
        [
            Part(RUST, 'clap', '4.0.0', 'MIT OR Apache-2.0', EVERYWHERE, (notices.text_id(text),)),
            Part(ENGINE, 'cffi', '2.0', 'MIT', ('linux-x64', 'linux-arm64')),
        ],
        {notices.text_id(text): text},
    )
    found = notices.parse('By hand\n\n' + notices.render(known))
    assert found == known
    assert notices.parse('By hand, without a marker') == Notices()


def test_markers_choose_the_packages_of_a_system() -> None:
    lock: dict[str, Any] = {
        'package': [
            {
                'name': 'folo-source',
                'version': '0',
                'dependencies': [
                    {'name': 'numpy'},
                    {'name': 'winrt', 'marker': "sys_platform == 'win32'"},
                    {
                        'name': 'cffi',
                        'marker': "sys_platform == 'linux' or sys_platform == 'win32'",
                    },
                ],
            },
            {'name': 'numpy', 'version': '2'},
            {'name': 'winrt', 'version': '3', 'dependencies': [{'name': 'typing'}]},
            {'name': 'cffi', 'version': '1'},
            {'name': 'typing', 'version': '4'},
            {'name': 'pytest', 'version': '9'},
        ]
    }
    linux = {'numpy': '2', 'cffi': '1'}
    assert notices.locked_packages(lock, 'folo-source', 'linux') == linux
    assert notices.locked_packages(lock, 'folo-source', 'win32') == {
        **linux,
        'winrt': '3',
        'typing': '4',
    }
    with pytest.raises(NoticesError, match='marker'):
        notices.marker_holds("python_version < '3'", 'linux')


def test_a_wheel_is_for_the_systems_of_its_tags() -> None:
    linux = 'Tag: cp313-cp313-manylinux_2_27_x86_64.manylinux_2_28_x86_64\n'
    assert notices.wheel_systems(linux) == ('linux-x64',)
    assert notices.wheel_systems('Tag: cp313-cp313-manylinux_2_28_aarch64') == ('linux-arm64',)
    assert notices.wheel_systems('Tag: cp313-cp313-win_amd64') == ('windows-x64',)
    assert notices.wheel_systems('Tag: py3-none-any') == tuple(notices.ENGINES)
    assert notices.wheel_systems('Tag: cp313-cp313-macosx_11_0_arm64') == ()


def write_wheel(folder: Path, name: str, version: str, tag: str, texts: dict[str, str]) -> Path:
    info = folder / f'{name}-{version}.dist-info'
    (info / 'licenses').mkdir(parents=True)
    (info / 'METADATA').write_text(
        f'Metadata-Version: 2.4\nName: {name}\nVersion: {version}\nLicense-Expression: MIT\n'
    )
    (info / 'WHEEL').write_text(f'Wheel-Version: 1.0\nTag: {tag}\n')
    for path, text in texts.items():
        (info / 'licenses' / path).write_text(text)
    return info


def test_installed_packages_give_their_licence_files(tmp_path: Path) -> None:
    texts = {'LICENSE': MIT, 'COPYING.txt': 'Other'}
    info = write_wheel(tmp_path, 'winrt_Windows.Media', '3.0', 'cp313-cp313-win_amd64', texts)
    wheel = notices.installed([tmp_path], ['winrt-windows-media'], Finder())[
        'winrt-windows-media', '3.0', 'windows-x64'
    ]
    assert wheel == Wheel('MIT', {'licenses/COPYING.txt': 'Other', 'licenses/LICENSE': MIT}, False)
    (info / 'sboms').mkdir()
    (info / 'sboms' / 'a.json').write_text('{"purl": "pkg:cargo/regex@1.0.0"}')
    assert notices.installed([tmp_path], ['winrt-windows-media'], Finder())[
        'winrt-windows-media', '3.0', 'windows-x64'
    ].crates


def test_a_licence_is_found_whatever_its_name(tmp_path: Path) -> None:
    # numpy's dragon4_LICENSE.txt was skipped once
    texts = {'dragon4_LICENSE.txt': MIT, 'terms.txt': 'Terms'}
    info = write_wheel(tmp_path, 'numpy', '2.0', 'cp313-cp313-win_amd64', texts)
    (info / 'RECORD').write_text(
        'numpy-2.0.dist-info/licenses/terms.txt,,\nnumpy/NOTICE,,\nnumpy/licence.py,,\n'
        'numpy/__pycache__/licence.pyc,,\n'
    )
    (tmp_path / 'numpy').mkdir()
    (tmp_path / 'numpy' / 'NOTICE').write_text('Notice')
    finder = Finder()
    wheel = notices.installed([tmp_path], ['numpy'], finder)['numpy', '2.0', 'windows-x64']
    assert set(wheel.files.values()) == {MIT, 'Terms', 'Notice'}
    assert finder.unknown == ['numpy: ../numpy/licence.py looks like a licence, but was not read']

    crate = tmp_path / 'crate'
    (crate / 'src').mkdir(parents=True)
    (crate / 'src' / 'foo_LICENSE.txt').write_text('Foo')
    (crate / 'src' / 'notice.rs').write_text('code')
    assert finder.package('crate', crate) == {'src/foo_LICENSE.txt': 'Foo'}
    assert finder.unknown[1:] == ['crate: src/notice.rs looks like a licence, but was not read']


def test_a_licence_is_found_in_a_folder_of_licences(tmp_path: Path) -> None:
    # REUSE's layout, LICENSES/<name>.txt, was skipped once, and so were these names
    texts = ('LICENSE', 'LICENSES/BSD-3-Clause.txt', 'LICENSING.md', 'LEGAL.txt', 'doc/EULA.txt')
    crate = tmp_path / 'crate'
    for file in (*texts, 'src/illegal.txt', 'README.md'):
        (crate / file).parent.mkdir(parents=True, exist_ok=True)
        (crate / file).write_text(file)
    finder = Finder()
    assert finder.package('crate', crate) == {file: file for file in sorted(texts)}

    info = write_wheel(tmp_path, 'foo', '1.0', 'py3-none-any', {'terms.txt': 'Terms'})
    (info / 'RECORD').write_text('foo/LICENSES/MIT.txt,,\nfoo/data/other.txt,,\n')
    (tmp_path / 'foo' / 'LICENSES').mkdir(parents=True)
    (tmp_path / 'foo' / 'LICENSES' / 'MIT.txt').write_text(MIT)
    wheel = notices.installed([tmp_path], ['foo'], finder)['foo', '1.0', 'linux-x64']
    assert set(wheel.files.values()) == {'Terms', MIT}
    assert finder.unknown == []


def test_a_file_that_is_left_out_needs_a_reason_in_the_settings(tmp_path: Path) -> None:
    (tmp_path / 'notice.rs').write_text('code')
    (tmp_path / 'LICENSE').write_text(MIT)
    finder = Finder((('crate', 'notice.rs'),))
    assert finder.package('crate', tmp_path) == {'LICENSE': MIT}
    assert finder.unknown == []
    finder.package('other', tmp_path)
    assert len(finder.unknown) == 1


def test_a_crate_that_builds_other_code_has_each_of_its_licences_named(sources: Sources) -> None:
    folder = Path(sources.rust.packages['clap', '4.0.0']['manifest_path']).parent
    (folder / 'lib').mkdir()
    (folder / 'lib' / 'AUTHORS.md').write_text('People')
    sources.check_built('clap', ['crate:clap/LICENSE-MIT'])
    assert sources.finder.unknown == ['clap: lib/AUTHORS.md is not in the texts of its part']


def test_the_interface_has_the_packages_of_its_source_maps(tmp_path: Path) -> None:
    sources = [
        '../../src/App.svelte',
        '../../node_modules/svelte/src/a.js',
        '..\\node_modules\\@scope\\name\\b.js',
        '../node_modules/a/node_modules/inner/c.js',
    ]
    (tmp_path / 'a.js.map').write_text(json.dumps({'sources': sources}))
    found = notices.bundled_packages(tmp_path.glob('*.js.map'))
    assert found == {
        'node_modules/svelte',
        'node_modules/@scope/name',
        'node_modules/a/node_modules/inner',
    }
    with pytest.raises(NoticesError, match='--ui-maps'):
        notices.bundled_packages([])


def test_the_toolchains_notices_give_the_crates_of_the_standard_library() -> None:
    page = (
        '<h2 id="longer-version">Longer version</h2>\n<p>Some words</p>\n'
        '<b>Copyright:</b> The Rust Project\n<h2 id="out-of-tree-dependencies">Others</h2>'
        '<h3>📦 cfg-if-1.0.4</h3><p><b>License:</b> MIT OR Apache-2.0</p>'
        '<pre>\nCopyright &#34;A&#34;\n</pre><pre>B</pre><h3>📦 no-text-1.0.0+x</h3>'
    )
    assert notices.std_notices(page) == {
        ('cfg-if', '1.0.4'): ('MIT OR Apache-2.0', ('Copyright "A"', 'B'))
    }
    assert notices.plain_page(page) == 'Longer version\nSome words\nCopyright: The Rust Project'


# ---- Putting it together, with one part of each kind


def gap(part: str, *ships: str) -> Matcher:
    return Matcher(part, ships or EVERYWHERE, 'why')


def make_config(**changes: Any) -> Config:
    settings: dict[str, Any] = {
        'accept': ('MIT',),
        'decisions': (),
        'gaps': (),
        'natives': (
            Native('Lib', '', 'MIT', ('linux-x64',), ('file:lib.txt',), '', '', 'cffi 2.0'),
        ),
        'not_frozen': ('pydantic',),
        'licences': {},
        'texts': {},
        'toolchain': '1.99.0',
        'std': (('cfg-if', '1.0.4', '', EVERYWHERE),),
        'python': '3.13.16',
        'python_files': ('_ssl.pyd',),
        'image': 'base@sha256:1',
        'left_out': (),
        'shipped': {'folo': EVERYWHERE},
        'not_shipped': ('xtask',),
        'no_row': (),
        'sources': (),
    }
    return Config(**(settings | changes))


@pytest.fixture
def sources(tmp_path: Path) -> Sources:
    """A crate, a crate of the standard library, two Python packages and an npm package."""
    crate = tmp_path / 'registry' / 'clap-4.0.0'
    crate.mkdir(parents=True)
    (crate / 'LICENSE-MIT').write_text(MIT)
    svelte = tmp_path / 'ui' / 'node_modules' / 'svelte'
    svelte.mkdir(parents=True)
    (svelte / 'LICENSE.md').write_text(MIT + ' Else')
    (tmp_path / LICENCES).mkdir(parents=True)
    (tmp_path / LICENCES / 'lib.txt').write_text('Lib')
    wheels = {
        ('cffi', '2.0', 'windows-x64'): Wheel('MIT', {'LICENSE': 'cffi for Windows'}, False),
        ('cffi', '2.0', 'linux-x64'): Wheel('MIT', {'LICENSE': 'cffi for Linux'}, False),
    }
    wheels |= {('pure', '1.0', system): Wheel('MIT', {'L': 'pure'}, False) for system in SYSTEMS}
    names = ('cffi', 'pure', 'pydantic')
    urls = ('cffi-2.0-cp313-win_amd64.whl', 'pure-1.0-py3-none-any.whl', 'pydantic-2-any.whl')
    lock: dict[str, Any] = {
        'package': [
            {
                'name': 'folo-source',
                'version': '0',
                'dependencies': [{'name': name} for name in names],
            },
            *(
                {'name': name, 'version': url.split('-')[1], 'wheels': [{'url': url}]}
                for name, url in zip(names, urls, strict=True)
            ),
        ]
    }
    manifest = {
        'source': 'registry',
        'license': 'MIT',
        'manifest_path': str(crate / 'Cargo.toml'),
    }
    return Sources(
        rust=Rust(
            {('clap', '4.0.0'): EVERYWHERE},
            {},
            {('clap', '4.0.0'): manifest},
            ('folo', 'xtask'),
            crate.parent,
            tmp_path / 'docs',
        ),
        std={('cfg-if', '1.0.4'): ('MIT', ('cfg-if',))},
        lock=lock,
        wheels=wheels,
        npm={'node_modules/svelte': {'version': '5.0.0', 'license': 'MIT'}},
        bundled={'node_modules/svelte'},
        toolchain='1.99.0',
        root=tmp_path,
    )


def rows(found: Notices) -> dict[tuple[str, str], tuple[tuple[str, ...], tuple[str, ...]]]:
    """The systems and texts by name and first system."""
    return {
        (part.name, part.ships[0]): (part.ships, tuple(found.texts[text] for text in part.texts))
        for part in found.parts
    }


def test_every_part_gets_its_texts_and_systems(sources: Sources) -> None:
    result = notices.assemble(sources, make_config(), Notices(), keep_gaps=False)
    engines = tuple(notices.ENGINES)
    assert rows(result.notices) == {
        ('clap', 'windows-x64'): (EVERYWHERE, (MIT,)),
        ('cfg-if', 'windows-x64'): (EVERYWHERE, ('cfg-if',)),
        ('cffi', 'windows-x64'): (('windows-x64',), ('cffi for Windows',)),
        ('cffi', 'linux-x64'): (('linux-x64',), ('cffi for Linux',)),
        ('cffi', 'linux-arm64'): (('linux-arm64',), ()),
        ('pure', 'windows-x64'): (engines, ('pure',)),
        ('svelte', 'windows-x64'): (EVERYWHERE, (MIT + ' Else',)),
        ('Lib', 'linux-x64'): (('linux-x64',), ('Lib',)),
    }
    assert {part.section for part in result.notices.parts} == {RUST, RUST_STD, ENGINE, UI, NATIVE}
    assert {part.version for part in result.notices.parts if part.name == 'Lib'} == {'cffi 2.0'}


def test_a_part_without_a_text_fails_unless_it_is_a_known_gap(sources: Sources) -> None:
    config = make_config()
    found = notices.assemble(sources, config, Notices(), keep_gaps=False).notices
    assert notices.problems(found, config) == [
        'cffi 2.0 (linux-arm64): no licence text, and not a known gap'
    ]
    assert notices.problems(found, make_config(gaps=(gap('cffi', 'linux-arm64'),))) == []
    assert notices.problems(found, make_config(gaps=(gap('cffi', 'linux-x64'),))) != []


def test_a_text_that_is_not_here_is_kept_while_the_version_is_the_same(sources: Sources) -> None:
    config = make_config()
    before = notices.assemble(sources, config, Notices(), keep_gaps=False).notices
    sources.wheels = {}
    sources.bundled = None
    after = notices.assemble(sources, config, before, keep_gaps=True)
    assert notices.render(after.notices) == notices.render(before)
    assert 'cffi 2.0 (linux-x64)' in after.uncompared

    sources.lock['package'][1]['version'] = '2.1'
    with pytest.raises(NoticesError, match='Lib inside cffi'):
        notices.assemble(sources, config, before, keep_gaps=True)
    config = make_config(natives=())
    after = notices.assemble(sources, config, before, keep_gaps=True)
    assert rows(after.notices)['cffi', 'windows-x64'][1] == ()
    assert len(notices.problems(after.notices, config)) == 1
    assert '- cffi 2.0 (linux-x64)' in notices.changes(before, after.notices)


def test_a_known_gap_stays_in_a_check_and_is_filled_by_generate(sources: Sources) -> None:
    config = make_config(gaps=(gap('cffi'),))
    wheels = sources.wheels
    sources.wheels = {key: wheel for key, wheel in wheels.items() if key[0] != 'cffi'}
    before = notices.assemble(sources, config, Notices(), keep_gaps=False).notices
    sources.wheels = wheels
    checked = notices.assemble(sources, config, before, keep_gaps=True)
    assert notices.render(checked.notices) == notices.render(before)
    assert 'cffi 2.0 (linux-x64)' in checked.readable
    generated = notices.assemble(sources, config, before, keep_gaps=False)
    assert rows(generated.notices)['cffi', 'linux-x64'][1] == ('cffi for Linux',)


def test_a_named_text_is_for_one_version(sources: Sources) -> None:
    sources.wheels = {}
    config = make_config(texts={'cffi 2.0': ('file:lib.txt',), 'pure 0.9': ('file:lib.txt',)})
    found = rows(notices.assemble(sources, config, Notices(), keep_gaps=False).notices)
    assert found['cffi', 'windows-x64'] == (tuple(notices.ENGINES), ('Lib',))
    assert found['pure', 'windows-x64'][1] == ()


def test_the_stored_texts_and_the_wheels_have_their_source(tmp_path: Path) -> None:
    folder = tmp_path / LICENCES
    folder.mkdir(parents=True)
    for name in ('a.txt', 'b.txt', 'c.txt'):
        (folder / name).write_bytes(b'text')
    digest = '982d9e3eb996f559e633f4d194def3761d909f5a3b647d1a851fead67c32c9d1'
    lock = {
        'package': [
            {'name': 'cffi', 'version': '2.0', 'wheels': [{'url': 'u', 'hash': 'sha256:1'}]},
        ]
    }
    config = make_config(
        sources=(
            Source('a.txt', digest, '', 'u', 'x'),
            Source('b.txt', 'other', '', 'u', 'x'),
            Source('d.txt', digest, '', 'u', 'x'),
            Source('', '', 'cffi 2.0', 'u', '1'),
            Source('', '', 'cffi 2.0', 'u', '2'),
        )
    )
    where = LICENCES.as_posix()
    assert notices.source_problems(config, lock, tmp_path) == [
        'cffi 2.0: uv.lock has other wheels than the one that was read',
        f'{where}/b.txt: not the text that was read',
        f'{where}/c.txt: no [[source]]',
        f'{where}/d.txt: not there',
    ]


def test_what_a_wheel_brings_needs_a_row(tmp_path: Path) -> None:
    info = write_wheel(tmp_path, 'pillow', '1.0', 'cp313-cp313-manylinux_2_28_x86_64', {})
    (info / 'RECORD').write_text(
        'pillow.libs/libfreetype-1.so.6,,\npillow.libs/libnew-2.so.1,,\nPIL/_imaging.so,,\n'
    )
    (info / 'sboms').mkdir()
    components = [
        {'name': 'pillow', 'purl': 'pkg:pypi/pillow@1.0'},
        {'name': 'pybind11', 'scope': 'excluded'},
        {'name': 'FreeType'},
        {'name': 'FriBiDi', 'scope': 'optional'},
    ]
    (info / 'sboms' / 'a.json').write_text(json.dumps({'components': components}))
    wheels = notices.installed([tmp_path], ['pillow'], Finder())
    assert notices.inside_problems(wheels, make_config()) == [
        'pillow 1.0 (linux-x64): brings libfreetype-1.so.6, which has no row',
        'pillow 1.0 (linux-x64): brings libnew-2.so.1, which has no row',
        'pillow 1.0 (linux-x64): names FreeType, which has no row',
        'pillow 1.0 (linux-x64): names FriBiDi, which has no row',
    ]
    freetype = Native(
        'FreeType', '2', 'FTL', ('linux-x64',), (), '', '', 'pillow 1.0',
        ('libfreetype-*', 'libnew-*'), ('FreeType',),
    )  # fmt: skip
    config = make_config(natives=(freetype,), no_row=(('pillow 1.0', 'FriBiDi'),))
    assert notices.inside_problems(wheels, config) == []
    config = make_config(natives=(freetype,), no_row=(('pillow 0.9', 'FriBiDi'),))
    assert len(notices.inside_problems(wheels, config)) == 1


def test_the_image_has_the_base_whose_texts_were_read(tmp_path: Path) -> None:
    dockerfile = tmp_path / 'Dockerfile'
    assert notices.image_problems(make_config(), dockerfile) == []
    dockerfile.write_text('FROM base@sha256:1\n')
    assert notices.image_problems(make_config(), dockerfile) == []
    for text in ('FROM base@sha256:2\n', 'FROM base@sha256:1 AS a\nFROM other\n# base@sha256:1\n'):
        dockerfile.write_text(text)
        assert len(notices.image_problems(make_config(), dockerfile)) == 1


def test_a_changed_text_and_a_new_crate_are_drift(sources: Sources, tmp_path: Path) -> None:
    config = make_config()
    before = notices.assemble(sources, config, Notices(), keep_gaps=False).notices
    (tmp_path / 'registry' / 'clap-4.0.0' / 'LICENSE-MIT').write_text('Changed')
    after = notices.assemble(sources, config, before, keep_gaps=True).notices
    assert notices.changes(before, after) == ['- clap 4.0.0', '+ clap 4.0.0']


def test_a_licence_nobody_accepted_needs_a_decision(sources: Sources) -> None:
    sources.npm = {'node_modules/svelte': {'version': '5.0.0', 'license': 'GPL-3.0'}}
    config = make_config(gaps=(gap('cffi'),))
    found = notices.assemble(sources, config, Notices(), keep_gaps=False).notices
    assert notices.problems(found, config) == ['svelte 5.0.0: the licence GPL-3.0 needs a decision']
    decision = notices.Decision(gap('svelte'), ('GPL-3.0',), settled=False)
    config = make_config(gaps=(gap('cffi'),), decisions=(decision,))
    assert notices.problems(found, config) == []
    sources.npm = {'node_modules/svelte': {'version': '5.0.0', 'license': 'X11 AND GPL-3.0'}}
    found = notices.assemble(sources, config, Notices(), keep_gaps=False).notices
    assert len(notices.problems(found, config)) == 1
    everywhere = notices.Decision(gap('*'), ('X11',), settled=False)
    config = make_config(gaps=(gap('cffi'),), decisions=(decision, everywhere))
    assert notices.problems(found, config) == []


def test_every_licence_beyond_deny_toml_waits_for_a_person() -> None:
    config = notices.load_config()
    deny = tomllib.loads((ROOT / 'deny.toml').read_text(encoding='utf-8'))
    assert set(config.accept) == set(deny['licenses']['allow'])
    points = '\n'.join(notices.open_points(Notices(), config, ROOT / 'packs'))
    for decision in config.decisions:
        if not decision.settled:
            assert (
                f'to decide: {decision.matcher.part}, {" and ".join(decision.licences)}' in points
            )
        assert decision.requires and decision.instead, decision
        assert 'accept' not in decision.instead


def test_a_new_toolchain_or_crates_inside_a_wheel_stop_the_script(sources: Sources) -> None:
    sources.toolchain = '2.0.0'
    with pytest.raises(NoticesError, match='list its crates again'):
        notices.assemble(sources, make_config(), Notices(), keep_gaps=False)
    sources.toolchain = '1.99.0'
    sources.wheels = {('cffi', '2.0', 'linux-x64'): Wheel('MIT', {'L': 'x'}, crates=True)}
    with pytest.raises(NoticesError, match='Rust crates inside'):
        notices.assemble(sources, make_config(), Notices(), keep_gaps=False)


def test_a_release_is_stopped_by_gaps_decisions_and_packs(tmp_path: Path) -> None:
    pack = tmp_path / 'folo' / 'effects'
    pack.mkdir(parents=True)
    (pack / 'folo-pack.json').write_text(json.dumps({'id': 'folo/effects', 'license': 'GPL-3.0'}))
    settled = notices.Decision(gap('A'), ('X',), settled=True)
    config = make_config(
        gaps=(gap('cffi'),),
        decisions=(settled, notices.Decision(gap('B'), ('Y',), False, 'this', 'that')),
    )
    assert notices.open_points(Notices(), config, tmp_path) == [
        'missing: cffi: why',
        'to decide: B, Y: why Requires: this. Instead: that.',
        'built-in pack folo/effects is GPL-3.0',
    ]
    assert notices.open_points(Notices(), make_config(), tmp_path / 'none') == []


def test_a_licence_that_asks_for_source_cannot_be_settled_without_an_offer(tmp_path: Path) -> None:
    def config(settled: bool, offer: str) -> Config:
        decision = notices.Decision(
            gap('libuuid'),
            ('LGPL-2.1-or-later',),
            settled,
            'this',
            'that',
            ('libuuid 1.0.3',),
            offer,
        )
        return make_config(decisions=(decision,))

    open_point = 'no source offer: libuuid: libuuid 1.0.3'
    assert open_point in notices.open_points(Notices(), config(False, ''), tmp_path)
    assert open_point in notices.open_points(Notices(), config(True, ''), tmp_path)
    assert len(notices.offer_problems(config(True, ''))) == 1
    offered = config(True, 'in the release, as libuuid-1.0.3.tar.gz')
    assert notices.open_points(Notices(), offered, tmp_path) == []
    assert notices.offer_problems(offered) == []
    document = notices.render(Notices(), notices.source_offers(offered))
    assert '- **libuuid:** in the release, as libuuid-1.0.3.tar.gz' in document
    assert notices.parse(document) == Notices()


def test_copyleft_parts_name_the_source_they_oblige_to() -> None:
    # An exception (WITH) can free a part from that; one for a file of its own is open
    for decision in notices.load_config().decisions:
        copyleft = any(
            licence.startswith(('GPL', 'LGPL', 'MPL')) and ' WITH ' not in licence
            for licence in decision.licences
        )
        if copyleft or decision.matcher.part == 'GCC runtime library (in numpy)':
            assert decision.source_of, decision.matcher.part


# ---- A frozen engine


def test_a_freeze_is_compared_with_the_notices(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    packages, build, own = tmp_path / 'site-packages', tmp_path / 'build', tmp_path / 'source'
    monkeypatch.setattr(sys, 'base_prefix', str(tmp_path / 'python'))
    for name in ('cffi', 'werkzeug'):
        info = write_wheel(packages, name, '2.0', 'py3-none-any', {'LICENSE': name})
        (packages / f'{name}.py').write_text('')
        (info / 'RECORD').write_text(f'{name}.py,,\n')
    build.mkdir()
    entries = {
        'COLLECT': ([('libz.so', str(tmp_path / 'usr' / 'libz.so'), 'BINARY')],),
        'PYZ': (
            'PYZ-00.pyz',
            [
                ('cffi', str(packages / 'cffi.py'), 'PYMODULE'),
                ('werkzeug', str(packages / 'werkzeug.py'), 'PYMODULE'),
                ('folo_source', str(own / 'folo_source' / '__init__.py'), 'PYMODULE'),
                ('os', str(tmp_path / 'python' / 'lib' / 'os.py'), 'PYMODULE'),
                ('_ssl', str(tmp_path / 'python' / '_ssl.pyd'), 'EXTENSION'),
                ('_dbm', str(tmp_path / 'python' / '_dbm.cpython-313.so'), 'EXTENSION'),
                ('winrt', '-', 'PYMODULE'),
            ],
        ),
        'PKG': ('x', {'BINARY': True}, [('folo-source', str(build / 'x.pyz'), 'PYZ')]),
    }
    for name, value in entries.items():
        (build / f'{name}-00.toc').write_text(repr(value))
    frozen = notices.read_freeze(build, [packages], [own])
    assert frozen.packages == {('cffi', '2.0'), ('werkzeug', '2.0')}
    assert frozen.others == {str(tmp_path / 'usr' / 'libz.so')}
    assert frozen.python == {'_ssl.pyd', '_dbm.cpython-313.so'}

    texts = (notices.text_id('cffi'),)
    known = Notices([Part(ENGINE, 'cffi', '2.0', 'MIT', ('linux-x64',), texts)])
    wheels = notices.installed([packages], ['cffi', 'werkzeug'], Finder())
    problems, others = notices.engine_problems(frozen, 'linux-x64', known, wheels, ['_ssl.pyd'])
    assert problems == [
        'werkzeug 2.0: in the frozen engine, but not in the notices',
        '_dbm.cpython-313.so: in the frozen engine, but not one of [python] files',
    ]
    assert len(others) == 1
    known.parts[0] = Part(ENGINE, 'cffi', '2.0', 'MIT', ('linux-x64',), ('other',))
    problems, _ = notices.engine_problems(frozen, 'linux-x64', known, wheels, [])
    assert problems[0] == 'cffi 2.0 (linux-x64): 1 of its texts are not in the notices'

    (build / 'PYZ-00.toc').unlink()
    with pytest.raises(NoticesError, match='PYZ'):
        notices.read_freeze(build, [packages], [own])


# ---- The committed file


def committed() -> Notices:
    return notices.parse(notices.NOTICES.read_text(encoding='utf-8'))


def test_the_committed_notices_have_no_problems() -> None:
    config = notices.load_config()
    found = committed()
    assert notices.problems(found, config) == []
    lock = tomllib.loads((ROOT / 'uv.lock').read_text(encoding='utf-8'))
    assert notices.source_problems(config, lock, ROOT) == []
    for part in found.parts:
        assert set(part.texts) <= set(found.texts), part
    for text, body in found.texts.items():
        assert notices.text_id(body) == text
    assert any('Juckett' in body for body in found.texts.values())  # numpy's dragon4
    head = notices.NOTICES.read_text(encoding='utf-8').partition(notices.MARKER)[0]
    assert '## Hyperion.NG' in head
    if any(part.name.startswith('FreeType') for part in found.parts):
        assert 'The FreeType Project (https://freetype.org)' in head
        assert 'based in part on the work of the Independent JPEG Group' in head
    assert '## Signify root certificates' in head


def test_what_is_linked_in_statically_has_a_row() -> None:
    names = {part.name for part in committed().parts}
    assert {
        'libgcc (in Python)',
        'libuuid (in Python)',
        'Microsoft C runtime in the programs',
        'winpthreads (in numpy)',
    } <= names


def test_the_image_base_is_described_as_it_is() -> None:
    licences = {part.name: part.licence for part in committed().parts}
    assert licences['ca-certificates (image)'] == 'MPL-2.0'  # without Debian's scripts
    assert licences['media-types (image)'] == 'LicenseRef-ad-hoc'  # not the public domain
    assert licences['PyInstaller'].endswith(' AND Apache-2.0')  # its run-time hooks


def test_the_committed_notices_have_the_locked_versions() -> None:
    found = committed()

    def versions(section: str) -> set[tuple[str, str]]:
        return {(part.name, part.version) for part in found.parts if part.section == section}

    cargo = tomllib.loads((ROOT / 'Cargo.lock').read_text(encoding='utf-8'))
    assert versions(RUST) <= {(each['name'], each['version']) for each in cargo['package']}
    npm = json.loads((ROOT / 'ui' / 'package-lock.json').read_text(encoding='utf-8'))['packages']
    assert versions(UI) == {
        (name, npm[f'node_modules/{name}']['version']) for name, _ in versions(UI)
    }
    lock = tomllib.loads((ROOT / 'uv.lock').read_text(encoding='utf-8'))
    left_out = notices.load_config().not_frozen
    expected: set[tuple[str, str]] = set()
    for system in notices.ENGINES.values():
        expected |= set(notices.locked_packages(lock, 'folo-source', system).items())
    assert versions(ENGINE) == {each for each in expected if each[0] not in left_out}
