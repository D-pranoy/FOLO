"""
THIRD_PARTY_NOTICES: what FOLO distributes besides its own code, with the licence
texts (RB-24 step 5, ADR-0023 D4). The text above the marker in that file is written
by hand; everything below it is written here. What no package manager knows, and what
is still missing, is in packaging/notices.toml. Standard library only.

    uv run python scripts/notices.py generate --ui-maps <folder>   # rewrite the file
    uv run python scripts/notices.py check --ui-maps <folder>      # fail when it is out of date
    uv run python scripts/notices.py engine build/folo-source      # compare it with a freeze

- Every program the repository builds is named in notices.toml, as shipped or not. The
  Rust crates come from `cargo tree`, for each system FOLO is built for: what the
  programs link, and the macros whose output they contain. Their texts are in cargo's
  registry, and the standard library's are in the toolchain.
- The engine's packages come from uv.lock. A package with compiled code has a wheel, and
  so a row, per system: the libraries inside differ. The texts are in the installed
  packages: this environment's, and those of each `--wheels <folder>`.
- The interface's packages come from the source maps of a build of it:
  `npx vite build --sourcemap --outDir <folder>`.
- A text that can't be read on this computer stays as it is in the file while the version
  is the same. With no text there either, the row says `missing`, which fails unless
  notices.toml lists it as a gap.
- `--release` also fails on every gap and on every decision that isn't settled: nothing is
  published before that.
"""

from __future__ import annotations

import argparse
import ast
import csv
import fnmatch
import hashlib
import html
import json
import os
import platform
import re
import subprocess
import sys
import tomllib
from collections import defaultdict
from collections.abc import Callable, Container, Iterable, Iterator, Mapping, Sequence
from dataclasses import dataclass, field, replace
from importlib import metadata
from pathlib import Path
from typing import Any, cast

ROOT = Path(__file__).resolve().parent.parent
NOTICES = ROOT / 'THIRD_PARTY_NOTICES'
CONFIG = ROOT / 'packaging' / 'notices.toml'
LICENCES = Path('packaging', 'licences')  # texts that come with no package

MARKER = '<!-- Written by scripts/notices.py from here on. Do not edit. -->'
MISSING = 'missing'
NOT_READ = 'not read'  # the licence of a part whose files haven't been read
FENCE = '~~~~~~'
ALL = 'all'

# What FOLO is built for, and how each is called in the file. The image's programs are
# static (musl), and it carries the node only.
SYSTEMS = {
    'windows-x64': ('x86_64-pc-windows-msvc',),
    'linux-x64': ('x86_64-unknown-linux-gnu',),
    'linux-arm64': ('aarch64-unknown-linux-gnu',),
    'image': ('x86_64-unknown-linux-musl', 'aarch64-unknown-linux-musl'),
}
# As they are built: Linux's capture agent with its portal, the image without the agent
WORKSPACE = ['--workspace', '--features=folo-capture/portal']
BUILDS = {system: WORKSPACE for system in SYSTEMS} | {
    'image': ['--package=folo-node', '--no-default-features']
}
# The systems with an engine, and what uv.lock's markers compare for them
ENGINES = {'windows-x64': 'win32', 'linux-x64': 'linux', 'linux-arm64': 'linux'}

RUST, RUST_STD, ENGINE, UI, NATIVE = SECTIONS = (
    'Rust programs',
    'Rust standard library',
    'Effect engine',
    'User interface',
    'Bundled native code',
)
ABOUT = {
    RUST: "The crates in FOLO's own programs.",
    RUST_STD: 'The Rust standard library in the same programs, and the crates inside it.',
    ENGINE: 'The Python packages in `folo-source`.',
    UI: 'The npm packages in the interface, which the node carries.',
    NATIVE: 'Code that no package manager lists: libraries inside other packages, the Python '
    'interpreter and the start program of the frozen engine.',
}
# What could be a licence or a notice, by its name or that of a folder it is in, such as
# LICENSES/MIT.txt. Files that can't be a text need an entry
# in notices.toml's [[not_a_licence]], and so does a text that is left out.
LOOKS_LIKE = re.compile(
    r'(?i)licen[sc](e|ing)|copying|copyright|copyleft|notice|patent|authors|contributors'
    r'|(?<![a-z])(legal|eula)(?![a-z])'
)
NO_TEXT = re.compile(
    r'(?i)\.(c|cc|cpp|h|hpp|html|js|json|mjs|pem|png|pm|py|pyi|rs|rtf|sh|toml|ts|yaml|yml)$'
)


class NoticesError(Exception):
    """The notices can't be worked out."""


@dataclass(frozen=True)
class Part:
    """One row of the file: something FOLO distributes."""

    section: str
    name: str
    version: str
    licence: str
    ships: tuple[str, ...]
    texts: tuple[str, ...] = ()  # the ids of its licence texts; none means missing

    @property
    def label(self) -> str:
        where = '' if self.ships == tuple(SYSTEMS) else f' ({", ".join(self.ships)})'
        return f'{self.name} {self.version}{where}'


@dataclass
class Notices:
    parts: list[Part] = field(default_factory=list[Part])
    texts: dict[str, str] = field(default_factory=dict[str, str])


# ---- Texts


def clean(text: str) -> str:
    """The text with plain line ends and nothing at the ends of its lines."""
    lines = [line.rstrip() for line in text.replace('\f', '').lstrip('\ufeff').splitlines()]
    return '\n'.join(lines).strip('\n')


def read_text(path: Path) -> str:
    data = path.read_bytes()
    try:
        return clean(data.decode('utf-8'))
    except UnicodeDecodeError:
        return clean(data.decode('latin-1'))


def text_id(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()[:12]


@dataclass
class Finder:
    """
    The licence files of a component. A file that looks like one is either read or named in
    [[not_a_licence]] with its reason; any other is in `unknown`, which fails the check.
    """

    left_out: tuple[tuple[str, str], ...] = ()  # component and file, with * for any
    unknown: list[str] = field(default_factory=list[str])

    def leaves_out(self, component: str, file: str) -> bool:
        return any(
            fnmatch.fnmatchcase(component, each) and fnmatch.fnmatchcase(file, pattern)
            for each, pattern in self.left_out
        )

    def read(self, component: str, folder: Path, files: Iterable[str]) -> dict[str, str]:
        """The texts of the files, by their path in the folder."""
        found: dict[str, str] = {}
        for file in files:
            if self.leaves_out(component, file):
                continue
            path = folder / file
            if NO_TEXT.search(file) or not path.is_file():
                self.unknown.append(f'{component}: {file} looks like a licence, but was not read')
            else:
                found[file] = read_text(path)
        return found

    def package(self, component: str, folder: Path) -> dict[str, str]:
        """The texts anywhere in the folder of a crate or an npm package."""
        files = [
            Path(where, name).relative_to(folder).as_posix()
            for where, _, names in os.walk(folder)
            for name in names
        ]
        return self.read(component, folder, sorted(filter(LOOKS_LIKE.search, files)))

    def wheel(self, component: str, info: Path, stated: Sequence[str]) -> dict[str, str]:
        """
        The texts of an installed package: everything in its metadata's `licenses` folder and
        what its `License-File` lines name, and what looks like one, there or in the package.
        """
        files = {
            file
            for path in info.rglob('*')
            if path.is_file() and LOOKS_LIKE.search(file := path.relative_to(info).as_posix())
        }
        for name in stated:
            if f'licenses/{name}' not in files and name not in files:
                files.add(f'licenses/{name}')
        record = info / 'RECORD'
        lines = record.read_text(encoding='utf-8').splitlines() if record.is_file() else []
        for name, *_ in csv.reader(lines):
            inside = name.startswith(f'{info.name}/') or '__pycache__' in name
            if not inside and LOOKS_LIKE.search(name):
                files.add(f'../{name}')
        return self.read(component, info, sorted(files))


# ---- The file


def render(notices: Notices, offers: Sequence[tuple[str, str]] = ()) -> str:
    """The generated half of the file."""
    out = [MARKER, '']
    for section in SECTIONS:
        parts = [part for part in notices.parts if part.section == section]
        if not parts:
            continue
        out += [f'### {section}', '', ABOUT[section], '']
        out += ['| Part | Version | Licence | Ships in | Texts |', '|---|---|---|---|---|']
        for part in sorted(parts, key=lambda p: (p.name.lower(), p.version, p.ships)):
            ships = ALL if part.ships == tuple(SYSTEMS) else ', '.join(part.ships)
            texts = ', '.join(part.texts) or MISSING
            out.append(f'| {part.name} | {part.version} | {part.licence} | {ships} | {texts} |')
        out.append('')
    if offers:
        out += ['## Source code', '', 'What some of the licences ask to be offered:', '']
        out += [f'- **{name}:** {offer}' for name, offer in offers] + ['']
    out += ['## Licence texts', '']
    users: dict[str, list[str]] = defaultdict(list)
    for part in sorted(notices.parts, key=lambda p: (p.name.lower(), p.version)):
        for text in part.texts:
            name = f'{part.name} {part.version}'
            if name not in users[text]:
                users[text].append(name)
    for text, names in sorted(users.items(), key=lambda item: (item[1][0].lower(), item[0])):
        body = notices.texts[text]
        if FENCE in body:
            raise NoticesError(f'{names[0]}: its licence text contains {FENCE}')
        out += [f'### Text {text}', '', f'For {", ".join(names)}.', '']
        out += [f'{FENCE}text', body, FENCE, '']
    return '\n'.join(out)


def parse(document: str) -> Notices:
    """What the generated half of a file says; nothing when it has none."""
    found = Notices()
    section = ''
    lines = iter(document.partition(MARKER)[2].splitlines())
    text = ''
    for line in lines:
        if line.startswith('### Text '):
            text = line.removeprefix('### Text ')
        elif line.startswith('### '):
            section = line.removeprefix('### ')
        elif line == f'{FENCE}text':
            body: list[str] = []
            for inside in lines:
                if inside == FENCE:
                    break
                body.append(inside)
            found.texts[text] = '\n'.join(body)
        elif line.startswith('| ') and not line.startswith('| Part |'):
            cells = [cell.strip() for cell in line.strip('|').split(' | ')]
            if len(cells) != 5:
                raise NoticesError(f'{NOTICES.name}: not a row of the table: {line}')
            name, version, licence, ships, texts = cells
            where = tuple(SYSTEMS) if ships == ALL else tuple(ships.split(', '))
            ids = () if texts == MISSING else tuple(texts.split(', '))
            found.parts.append(Part(section, name, version, licence, where, ids))
    return found


# ---- Licences


def allowed(expression: str, accept: Iterable[str]) -> bool:
    """Whether an SPDX expression can be met with the accepted licences alone."""
    accepted = set(accept)
    tokens = re.findall(r'[()/]|[^\s()/]+', expression)
    at = 0

    def peek() -> str:
        return tokens[at] if at < len(tokens) else ''

    def either() -> bool:
        nonlocal at
        met = both()
        while peek() in ('OR', '/'):  # crates once wrote MIT/Apache-2.0
            at += 1
            met = both() or met
        return met

    def both() -> bool:
        nonlocal at
        met = one()
        while peek() == 'AND':
            at += 1
            met = one() and met
        return met

    def one() -> bool:
        nonlocal at
        token = peek()
        at += 1
        if token == '(':
            met = either()
            if peek() != ')':
                raise NoticesError(f'not a licence expression: {expression}')
            at += 1
            return met
        if token in ('', ')', 'AND', 'OR', 'WITH', '/'):
            raise NoticesError(f'not a licence expression: {expression}')
        if peek() == 'WITH':
            token = f'{token} WITH {tokens[at + 1] if at + 1 < len(tokens) else ""}'
            at += 2
        return token in accepted

    met = either()
    if at != len(tokens):
        raise NoticesError(f'not a licence expression: {expression}')
    return met


# ---- Settings


@dataclass(frozen=True)
class Matcher:
    """The parts an entry of notices.toml is about, by name and system."""

    part: str  # with * for any
    ships: tuple[str, ...]
    why: str

    def matches(self, part: Part) -> bool:
        return fnmatch.fnmatchcase(part.name, self.part) and set(part.ships) <= set(self.ships)


@dataclass(frozen=True)
class Decision:
    """A licence, or a lack of one, that somebody has to accept."""

    matcher: Matcher  # with what is known, stated neutrally, as its `why`
    licences: tuple[str, ...]
    settled: bool
    requires: str = ''  # what accepting it obliges to
    instead: str = ''  # what could be done to not need it
    source_of: tuple[str, ...] = ()  # the source that has to be given with it
    offer: str = ''  # where that source is, for whoever gets FOLO


@dataclass(frozen=True)
class Native:
    """A part that no package manager lists."""

    name: str
    version: str
    licence: str
    ships: tuple[str, ...]
    texts: tuple[str, ...]  # where its texts are, see Sources.text
    built_by: str  # the crate that builds it in, which gives the version and the systems
    locked: str  # the package of uv.lock it is, which gives the version
    inside: str  # the package of uv.lock it was found in, with the version looked at
    files: tuple[str, ...] = ()  # its libraries in a wheel, with * for any
    components: tuple[str, ...] = ()  # its names in the wheel's lists of components


@dataclass(frozen=True)
class Source:
    """Where a text was read: a file under packaging/licences, or a wheel."""

    file: str
    sha256: str  # of the file
    wheel: str  # name and version
    url: str
    download: str  # the SHA-256 of what is at the URL


@dataclass(frozen=True)
class Config:
    accept: tuple[str, ...]
    decisions: tuple[Decision, ...]
    gaps: tuple[Matcher, ...]
    natives: tuple[Native, ...]
    not_frozen: tuple[str, ...]
    licences: Mapping[str, str]  # of Python packages whose metadata has no expression
    texts: Mapping[str, tuple[str, ...]]  # of packages without their own, by name and version
    toolchain: str
    std: tuple[tuple[str, str, str, tuple[str, ...]], ...]  # name, version, licence, systems
    python: str  # the version of the interpreter a release freezes
    python_files: tuple[str, ...]  # its compiled files that the notices cover
    image: str  # the base of the container image
    left_out: tuple[tuple[str, str], ...]  # files that look like a licence, by component
    shipped: Mapping[str, tuple[str, ...]]  # the programs, with their systems
    not_shipped: tuple[str, ...]  # programs of the repository that stay in it
    no_row: tuple[tuple[str, str], ...]  # components a wheel names that need no row
    sources: tuple[Source, ...]


def matcher(entry: Mapping[str, Any]) -> Matcher:
    ships = tuple(entry.get('ships', SYSTEMS))
    if unknown := set(ships) - set(SYSTEMS):
        raise NoticesError(f'{CONFIG.name}: no such system: {", ".join(sorted(unknown))}')
    return Matcher(entry['part'], ships, entry['why'])


def load_config(path: Path = CONFIG, deny: Path = ROOT / 'deny.toml') -> Config:
    raw = tomllib.loads(path.read_text(encoding='utf-8'))
    accept = tomllib.loads(deny.read_text(encoding='utf-8'))['licenses']['allow']
    std = raw['rust-std']
    return Config(
        accept=tuple(accept),
        decisions=tuple(
            Decision(
                matcher(entry | {'why': entry['facts']}),
                tuple(entry['licences']),
                entry['settled'],
                entry['requires'],
                entry['instead'],
                tuple(entry.get('source_of', ())),
                entry.get('offer', ''),
            )
            for entry in raw.get('decision', ())
        ),
        gaps=tuple(matcher(entry) for entry in raw.get('gap', ())),
        natives=tuple(
            Native(
                entry['name'],
                entry.get('version', ''),
                entry['licence'],
                tuple(entry.get('ships', ())),
                tuple(entry['texts']),
                entry.get('built_by', ''),
                entry.get('locked', ''),
                entry.get('inside', ''),
                tuple(entry.get('files', ())),
                tuple(entry.get('components', ())),
            )
            for entry in raw.get('native', ())
        ),
        not_frozen=tuple(raw['engine']['not_frozen']),
        licences=raw['engine'].get('licences', {}),
        texts={name: tuple(texts) for name, texts in raw.get('texts', {}).items()},
        toolchain=std['toolchain'],
        std=tuple(
            (
                entry['name'],
                entry['version'],
                entry.get('licence', ''),
                tuple(entry.get('ships', SYSTEMS)),
            )
            for entry in std['crates']
        ),
        python=raw['python']['version'],
        python_files=tuple(raw['python']['files']),
        image=raw['image']['base'],
        left_out=tuple(
            (entry['part'], file)
            for entry in raw.get('not_a_licence', ())
            for file in entry['files']
        ),
        shipped={name: tuple(ships) for name, ships in raw['programs']['shipped'].items()},
        not_shipped=tuple(raw['programs']['not_shipped']),
        no_row=tuple(
            (entry['inside'], component)
            for entry in raw.get('no_row', ())
            for component in entry['components']
        ),
        sources=tuple(
            Source(
                entry.get('file', ''),
                entry.get('sha256', ''),
                entry.get('wheel', ''),
                entry['from'],
                entry['download_sha256'],
            )
            for entry in raw.get('source', ())
        ),
    )


# ---- Rust


def tree_crates(tree: str, programs: Sequence[str]) -> set[tuple[str, str]]:
    """
    The crates of the programs in the output of `cargo tree --prefix depth`. A macro counts,
    since what it writes is compiled in; what only the macro itself needs doesn't.
    """
    needs: dict[tuple[str, str], set[tuple[str, str]]] = defaultdict(set)
    macros: set[tuple[str, str]] = set()
    own: set[tuple[str, str]] = set()
    roots: set[tuple[str, str]] = set()
    above: list[tuple[str, str]] = []
    for line in tree.splitlines():
        match = re.match(r'(\d+)(\S+) v(\S+)(.*)$', line)
        if match is None:
            continue
        depth, crate, rest = int(match[1]), (match[2], match[3]), match[4]
        del above[depth:]
        if above:
            needs[above[-1]].add(crate)
        elif crate[0] in programs:
            roots.add(crate)
        above.append(crate)
        if '(proc-macro)' in rest:
            macros.add(crate)
        if re.search(r'\((?:/|[A-Za-z]:\\)', rest):
            own.add(crate)
    if missing := set(programs) - {name for name, _ in roots}:
        raise NoticesError(f'cargo tree: no {", ".join(sorted(missing))}')
    found: set[tuple[str, str]] = set()
    waiting = list(roots)
    while waiting:
        crate = waiting.pop()
        if crate not in found:
            found.add(crate)
            if crate not in macros:
                waiting += needs[crate]
    return found - own


def run(command: Sequence[str]) -> str:
    try:
        done = subprocess.run(command, cwd=ROOT, capture_output=True, encoding='utf-8', check=False)
    except OSError as error:
        raise NoticesError(f'{command[0]}: {error}') from error
    if done.returncode:
        raise NoticesError(f'{" ".join(command[:2])} failed:\n{done.stderr.strip()}')
    return done.stdout


@dataclass
class Rust:
    """What cargo knows about the programs."""

    crates: dict[tuple[str, str], tuple[str, ...]]  # the systems of each crate
    builds: dict[str, tuple[str, tuple[str, ...]]]  # build tools: version and systems
    packages: dict[tuple[str, str], Mapping[str, Any]]
    programs: tuple[str, ...]  # every program the workspace builds
    registry: Path | None
    docs: Path  # the toolchain's own notices


def workspace_programs(packages: Iterable[Mapping[str, Any]]) -> dict[str, str]:
    """The programs the workspace's crates build, and the crate of each."""
    return {
        target['name']: package['name']
        for package in packages
        if not package['source']
        for target in package['targets']
        if 'bin' in target['kind']
    }


def other_programs(root: Path) -> list[str]:
    """What the repository builds programs from beside the workspace: freezes and an app."""
    found = [*root.glob('packaging/*.spec'), *root.glob('packaging/**/tauri.conf.json')]
    found += root.glob('shell/**/Cargo.toml')
    return sorted(path.relative_to(root).as_posix() for path in found)


def program_problems(programs: Iterable[str], config: Config) -> list[str]:
    """Programs nobody has said are shipped or not, and names of programs that are gone."""
    there = set(programs)
    listed = {*config.shipped, *config.not_shipped}
    found = [
        f'{name}: neither shipped nor not_shipped in [programs] of {CONFIG.name}'
        for name in sorted(there - listed)
    ]
    return found + [f'{name}: in [programs], but not built' for name in sorted(listed - there)]


def read_rust(
    shipped: Mapping[str, Sequence[str]],
    built_by: Iterable[str],
    offline: bool,
    call: Callable[..., str] = run,
) -> Rust:
    extra = ['--offline'] if offline else []
    raw = json.loads(
        call(['cargo', 'metadata', '--locked', '--all-features', '--format-version=1', *extra])
    )
    packages = {(p['name'], p['version']): p for p in raw['packages']}
    programs = workspace_programs(raw['packages'])
    ships: dict[tuple[str, str], list[str]] = defaultdict(list)
    builds: dict[str, tuple[str, tuple[str, ...]]] = {}
    for system, targets in SYSTEMS.items():
        crates = [programs[name] for name in programs if system in shipped.get(name, ())]
        for target in targets:
            command = ['cargo', 'tree', '--locked', '--prefix=depth', *BUILDS[system]]
            command += [f'--target={target}', *extra]
            for crate in tree_crates(call([*command, '--edges=normal']), crates):
                if system not in ships[crate]:
                    ships[crate].append(system)
            built = call([*command, '--edges=normal,build'])
            for name in built_by:
                if match := re.search(rf'(?m)^\d+{re.escape(name)} v(\S+)', built):
                    before = builds.get(name, ('', ()))[1]
                    if system not in before:
                        builds[name] = (match[1], (*before, system))
    folders = [Path(p['manifest_path']).parent.parent for p in packages.values() if p['source']]
    return Rust(
        crates={crate: tuple(systems) for crate, systems in ships.items()},
        builds=builds,
        packages=packages,
        programs=tuple(programs),
        registry=folders[0] if folders else None,
        docs=Path(call(['rustc', '--print=sysroot']).strip()) / 'share' / 'doc' / 'rust',
    )


def std_notices(page: str) -> dict[tuple[str, str], tuple[str, tuple[str, ...]]]:
    """The licence and texts of each crate in the toolchain's COPYRIGHT-library.html."""
    found: dict[tuple[str, str], tuple[str, tuple[str, ...]]] = {}
    for block in page.split('<h3>')[1:]:
        title = re.match(r'\W*([\w-]+?)-(\d+\.\d+\.\d+\S*)</h3>', block)
        licence = re.search(r'<b>License:</b>\s*(.*?)</p>', block)
        if title and licence:
            texts = re.findall(r'<pre>(.*?)</pre>', block, re.S)
            found[title[1], title[2]] = (
                html.unescape(licence[1]).strip(),
                tuple(clean(html.unescape(text)) for text in texts),
            )
    return found


def plain_page(page: str) -> str:
    """The words of COPYRIGHT-library.html, without its list of crates."""
    own = page.partition('id="longer-version"')[2].partition('id="out-of-tree')[0]
    words = html.unescape(re.sub(r'<[^>]*>', '', own.partition('>')[2].rpartition('<')[0]))
    lines = [line.strip() for line in words.splitlines()]
    return clean(re.sub(r'\n{3,}', '\n\n', '\n'.join(lines)))


# ---- Python


def marker_holds(marker: str, system: str) -> bool:
    """Evaluates the kind of marker uv.lock holds: comparisons joined by `and` and `or`."""
    values = {'sys_platform': system, 'implementation_name': 'cpython'}

    def holds(comparison: str) -> bool:
        match = re.fullmatch(r"\s*(\w+) (==|!=) '([^']*)'\s*", comparison)
        if match is None or match[1] not in values:
            raise NoticesError(f'uv.lock: a marker this script cannot read: {marker}')
        return (values[match[1]] == match[3]) == (match[2] == '==')

    return any(all(map(holds, each.split(' and '))) for each in marker.split(' or '))


def locked_packages(lock: Mapping[str, Any], project: str, system: str) -> dict[str, str]:
    """The run-time dependencies of a project, and theirs, with their locked versions."""
    packages = {package['name']: package for package in lock['package']}
    found: dict[str, str] = {}
    waiting = [project]
    while waiting:
        for need in packages[waiting.pop()].get('dependencies', ()):
            if 'extra' in need:
                raise NoticesError(f'uv.lock: {need["name"]} is needed with extras')
            if need['name'] not in found and marker_holds(
                need.get('marker', "sys_platform != ''"), system
            ):
                found[need['name']] = packages[need['name']]['version']
                waiting.append(need['name'])
    return found


def normal_name(name: str) -> str:
    return re.sub(r'[-_.]+', '-', name).lower()


def wheel_systems(tags: str) -> tuple[str, ...]:
    """The systems of a wheel, by the `Tag:` lines of its WHEEL file."""
    found: list[str] = []
    for tag in re.findall(r'(?m)^Tag: (\S+)', tags):
        for name in tag.rpartition('-')[2].split('.'):
            if name == 'any':
                return tuple(ENGINES)
            if name == 'win_amd64':
                found.append('windows-x64')
            elif name.startswith(('manylinux', 'linux')):
                if name.endswith('x86_64'):
                    found.append('linux-x64')
                elif name.endswith('aarch64'):
                    found.append('linux-arm64')
    return tuple(dict.fromkeys(found))


@dataclass(frozen=True)
class Wheel:
    """An installed package."""

    licence: str
    files: Mapping[str, str]  # its licence texts, by their path in the wheel's metadata
    crates: bool = False  # it has Rust crates inside, which its licence files don't cover
    libraries: tuple[str, ...] = ()  # the shared libraries it brings
    components: tuple[str, ...] = ()  # what its lists of components (SBOMs) name


def wheel_libraries(info: Path) -> tuple[str, ...]:
    """The libraries of others that a wheel's tools put into it, by its RECORD."""
    record = info / 'RECORD'
    lines = record.read_text(encoding='utf-8').splitlines() if record.is_file() else []
    names = [row[0] for row in csv.reader(lines) if row]
    return tuple(
        sorted(
            name.rpartition('/')[2]
            for name in names
            if re.search(r'\.libs/.*(\.so|\.dll)|\.dll$', name.lower())
        )
    )


def wheel_components(bom: Mapping[str, Any]) -> Iterator[str]:
    """The foreign components of a CycloneDX list: not Python packages, nor build tools."""
    for component in bom.get('components', ()):
        tool = component.get('scope') == 'excluded'
        if not tool and not str(component.get('purl', '')).startswith('pkg:pypi/'):
            yield component['name']


def installed(
    folders: Iterable[Path], wanted: Container[str], finder: Finder
) -> dict[tuple[str, str, str], Wheel]:
    """The packages in the folders, by name, version and system."""
    found: dict[tuple[str, str, str], Wheel] = {}
    for folder in folders:
        for info in sorted(folder.glob('*.dist-info')):
            if not (info / 'WHEEL').is_file():
                continue
            data = metadata.PathDistribution(info).metadata
            expression = str(data.get('License-Expression', ''))
            boms = [
                bom.read_text(encoding='utf-8') for bom in sorted((info / 'sboms').glob('*.json'))
            ]
            name = normal_name(str(data['Name']))
            if name not in wanted:
                continue
            wheel = Wheel(
                expression,
                finder.wheel(name, info, data.get_all('License-File') or ()),
                any('pkg:cargo/' in bom for bom in boms),
                wheel_libraries(info),
                tuple(sorted({name for bom in boms for name in wheel_components(json.loads(bom))})),
            )
            for system in wheel_systems((info / 'WHEEL').read_text(encoding='utf-8')):
                key = (name, str(data['Version']), system)
                found.setdefault(key, wheel)
    return found


def this_system() -> str:
    machine = {'amd64': 'x64', 'x86_64': 'x64', 'arm64': 'arm64', 'aarch64': 'arm64'}
    system = 'windows' if sys.platform == 'win32' else sys.platform
    return f'{system}-{machine.get(platform.machine().lower(), platform.machine())}'


# ---- The interface


def bundled_packages(maps: Iterable[Path]) -> set[str]:
    """The npm packages whose code is in a build: their places in package-lock.json."""
    found: set[str] = set()
    count = 0
    for path in maps:
        count += 1
        for source in json.loads(path.read_text(encoding='utf-8'))['sources']:
            _, first, inside = source.replace('\\', '/').partition('/node_modules/')
            if first:
                # A package can have others of its own: a/node_modules/b isn't the b beside a
                match = re.match(r'(?:.*/node_modules/)?(?:@[^/]+/)?[^/]+', inside)
                found.add(f'node_modules/{match[0] if match else inside}')
    if not count:
        raise NoticesError('--ui-maps: no .js.map files (build with `vite build --sourcemap`)')
    return found


# ---- Putting it together


@dataclass
class Sources:
    """Everything that is read, so that the rest is only thinking."""

    rust: Rust
    std: Mapping[tuple[str, str], tuple[str, tuple[str, ...]]]
    lock: Mapping[str, Any]
    wheels: Mapping[tuple[str, str, str], Wheel]
    npm: Mapping[str, Any]  # package-lock.json's packages
    bundled: set[str] | None  # None: no source maps were given
    toolchain: str  # rust-toolchain.toml's
    finder: Finder = field(default_factory=Finder)
    root: Path = ROOT

    def crate_texts(self, name: str, version: str) -> tuple[str, ...]:
        package = self.rust.packages.get((name, version))
        if package is not None:
            folder = Path(package['manifest_path']).parent
        elif self.rust.registry is not None:
            folder = self.rust.registry / f'{name}-{version}'
        else:
            return ()
        found = self.finder.package(name, folder)
        stated = str(package.get('license_file') or '') if package else ''
        if stated and stated not in found:
            found |= self.finder.read(name, folder, [stated])
        return tuple(found.values())

    def check_built(self, name: str, texts: Sequence[str]) -> None:
        """A crate that compiles other code in: each of its licence files is named, or left out."""
        for (crate, _), package in self.rust.packages.items():
            if crate == name:
                found = self.finder.package(name, Path(package['manifest_path']).parent)
                for file in found.keys() - {text.partition('/')[2] for text in texts}:
                    self.finder.unknown.append(f'{name}: {file} is not in the texts of its part')

    def text(self, where: str, system: str) -> tuple[str, ...]:
        """
        The texts at a place notices.toml names: `file:` under packaging/licences,
        `toolchain:` in the Rust toolchain's documentation, `crate:<name>/<path>` in a crate,
        `package:<name>/<path>` in the metadata of this system's wheel of a package, and
        `project:<name>/<path>` the same of any system's.
        """
        kind, _, rest = where.partition(':')
        if kind in ('package', 'project'):
            name, _, inside = rest.partition('/')
            for (package, _, found), wheel in self.wheels.items():
                if package == name and (kind == 'project' or found == system):
                    return (wheel.files[inside],) if inside in wheel.files else ()
            return ()
        if kind == 'file':
            path = self.root / LICENCES / rest
            if not path.is_file():
                raise NoticesError(f'{CONFIG.name}: no such file: {rest}')
        elif kind == 'toolchain':
            path = self.rust.docs / rest
        elif kind == 'crate':
            name, _, inside = rest.partition('/')
            for (crate, _), package in self.rust.packages.items():
                if crate == name:
                    return (read_text(Path(package['manifest_path']).parent / inside),)
            return ()
        else:
            raise NoticesError(f'{CONFIG.name}: not a place of a text: {where}')
        if not path.is_file():
            return ()
        text = read_text(path)
        return (plain_page(text) if path.suffix == '.html' else text,)


def gather(sources: Sources, config: Config, before: Notices) -> Iterator[tuple[Part, list[str]]]:
    """Every part with the licence texts that can be read here."""

    def own_or_named(name: str, version: str, texts: Sequence[str], system: str) -> list[str]:
        found = list(texts)
        for where in () if found else config.texts.get(f'{name} {version}', ()):
            found += sources.text(where, system)
        return found

    def licence_of(name: str, version: str) -> str:
        """A Python package's licence: the same for every system, unlike what's inside."""
        found = [
            wheel.licence for key, wheel in sources.wheels.items() if key[:2] == (name, version)
        ]
        found.append(config.licences.get(name, ''))
        found += [
            part.licence
            for part in before.parts
            if (part.section, part.name, part.version) == (ENGINE, name, version)
        ]
        return next((licence for licence in found if licence not in ('', NOT_READ)), NOT_READ)

    rust = sources.rust
    for (name, version), ships in rust.crates.items():
        licence = rust.packages[name, version]['license'] or 'none stated'
        texts = own_or_named(name, version, sources.crate_texts(name, version), ships[0])
        yield Part(RUST, name, version, licence, ships), texts

    if sources.toolchain != config.toolchain:
        raise NoticesError(
            f'{CONFIG.name}: lists the standard library of Rust {config.toolchain}, but '
            f'rust-toolchain.toml has {sources.toolchain}: list its crates again'
        )
    everywhere = tuple(SYSTEMS)
    for name, version, stated, ships in config.std:
        licence, found = sources.std.get((name, version), ('', ()))
        if not found and (package := rust.packages.get((name, version))) is not None:
            licence = package['license'] or ''
        licence = stated or licence
        texts = own_or_named(name, version, found or sources.crate_texts(name, version), ships[0])
        for part in before.parts:
            if part.section == RUST_STD and (part.name, part.version) == (name, version):
                licence = licence or part.licence
        yield Part(RUST_STD, name, version, licence or NOT_READ, ships), texts

    pure: dict[str, str] = {}
    for system, platform_name in ENGINES.items():
        for name, version in locked_packages(sources.lock, 'folo-source', platform_name).items():
            if name in config.not_frozen:
                continue
            package = next(p for p in sources.lock['package'] if p['name'] == name)
            wheel = sources.wheels.get((name, version, system))
            licence = licence_of(name, version)
            texts = own_or_named(name, version, list(wheel.files.values()) if wheel else (), system)
            if wheel and wheel.crates:
                raise NoticesError(f'{name}: has Rust crates inside, which nothing here covers')
            if all(each['url'].endswith('-any.whl') for each in package['wheels']):
                if name not in pure:
                    pure[name] = version
                    ships = tuple(
                        each
                        for each, other in ENGINES.items()
                        if name in locked_packages(sources.lock, 'folo-source', other)
                    )
                    yield Part(ENGINE, name, version, licence, ships), texts
            else:
                yield Part(ENGINE, name, version, licence, (system,)), texts

    bundled = sources.bundled
    if bundled is None:
        bundled = {f'node_modules/{part.name}' for part in before.parts if part.section == UI}
    for place in bundled:
        package = sources.npm.get(place)
        if package is None:
            raise NoticesError(f'{place}: in the interface, but not in package-lock.json')
        name = place.rpartition('node_modules/')[2]
        folder = sources.root / 'ui' / place
        version, licence = package['version'], package.get('license', 'none stated')
        files = sources.finder.package(name, folder)
        texts = own_or_named(name, version, list(files.values()), ALL)
        yield Part(UI, name, version, licence, everywhere), texts

    locked = {each['name']: each.get('version', '') for each in sources.lock['package']}
    for native in config.natives:
        version, ships = native.version, native.ships
        if native.built_by:
            if native.built_by not in rust.builds:
                continue
            crate, ships = rust.builds[native.built_by]
            sources.check_built(native.built_by, native.texts)
            version = crate.partition('+')[2] or crate
        if native.locked:
            version = locked[native.locked]
        if native.inside:
            package, _, looked_at = native.inside.partition(' ')
            if locked[package] != looked_at:
                raise NoticesError(
                    f'{CONFIG.name}: lists {native.name} inside {native.inside}, but uv.lock has '
                    f'{locked[package]}: look what is inside again'
                )
            version = version or native.inside
        for system in ships:
            found = [sources.text(where, system) for where in native.texts]
            texts = [text for each in found for text in each] if all(found) else []
            yield Part(NATIVE, native.name, version, native.licence, (system,)), texts


@dataclass
class Result:
    notices: Notices
    uncompared: list[str]  # taken over from the file, since the text isn't here
    readable: list[str]  # known gaps, whose text is here


def merged(parts: Iterable[Part]) -> list[Part]:
    """One row for the rows of a part that differ only in their system."""
    systems: dict[Part, set[str]] = defaultdict(set)
    for part in parts:
        systems[replace(part, ships=())].update(part.ships)
    return [
        replace(part, ships=tuple(system for system in SYSTEMS if system in found))
        for part, found in systems.items()
    ]


def assemble(sources: Sources, config: Config, before: Notices, keep_gaps: bool) -> Result:
    """
    The notices as they should be. Texts that aren't here come from the file as it is;
    with `keep_gaps`, so do those of a known gap, whatever is here.
    """
    result = Result(Notices(), [], [])
    parts: list[Part] = []
    for part, texts in gather(sources, config, before):
        split = part.section in (ENGINE, NATIVE)
        known = [
            old
            for old in before.parts
            if (old.section, old.name, old.version) == (part.section, part.name, part.version)
            and (not split or set(part.ships) <= set(old.ships))
        ]
        ids = tuple(dict.fromkeys(text_id(text) for text in texts))
        if keep_gaps and known and is_gap(config, part):
            if ids and ids != known[0].texts:
                result.readable.append(part.label)
            ids = known[0].texts
            part = replace(part, licence=known[0].licence)
            result.notices.texts |= {each: before.texts[each] for each in ids}
        elif ids:
            result.notices.texts |= {text_id(text): text for text in texts}
        elif known and known[0].texts:
            ids = known[0].texts
            result.notices.texts |= {each: before.texts[each] for each in ids}
            result.uncompared.append(part.label)
        parts.append(replace(part, texts=ids))
    result.notices.parts = merged(parts)
    return result


def is_gap(config: Config, part: Part) -> bool:
    return any(gap.matches(part) for gap in config.gaps)


def accepted(part: Part, config: Config) -> bool:
    """Whether a part's licence is met by those deny.toml allows and those of its decisions."""
    licences = [*config.accept]
    for decision in config.decisions:
        if decision.matcher.matches(part):
            licences += decision.licences
    try:
        return part.licence in licences or allowed(part.licence, licences)
    except NoticesError:
        return False


def problems(notices: Notices, config: Config) -> list[str]:
    """What must not be in the file: a part without a text or with a licence nobody accepted."""
    found: list[str] = []
    for part in notices.parts:
        if not part.texts and not is_gap(config, part):
            found.append(f'{part.label}: no licence text, and not a known gap')
        if (part.texts or part.licence != NOT_READ) and not accepted(part, config):
            found.append(f'{part.label}: the licence {part.licence} needs a decision')
    return found


def source_problems(config: Config, lock: Mapping[str, Any], root: Path) -> list[str]:
    """Texts under packaging/licences without their source, and wheels that aren't locked."""
    found: list[str] = []
    listed = {source.file: source.sha256 for source in config.sources if source.file}
    folder = root / LICENCES
    files = {path.relative_to(folder).as_posix() for path in folder.rglob('*') if path.is_file()}
    found += [f'{LICENCES.as_posix()}/{file}: no [[source]]' for file in files - set(listed)]
    found += [f'{LICENCES.as_posix()}/{file}: not there' for file in set(listed) - files]
    for file in files & set(listed):
        if hashlib.sha256((folder / file).read_bytes()).hexdigest() != listed[file]:
            found.append(f'{LICENCES.as_posix()}/{file}: not the text that was read')
    locked = {
        (f'{package["name"]} {package["version"]}', wheel['url'], wheel['hash'])
        for package in lock['package']
        for wheel in package.get('wheels', ())
    }
    for source in config.sources:
        if source.wheel and (source.wheel, source.url, f'sha256:{source.download}') not in locked:
            found.append(f'{source.wheel}: uv.lock has other wheels than the one that was read')
    return sorted(found)


def inside_problems(wheels: Mapping[tuple[str, str, str], Wheel], config: Config) -> list[str]:
    """Libraries and components in the wheels that no part of the notices is about."""
    found: set[str] = set()
    for (name, version, system), wheel in wheels.items():
        package = f'{name} {version}'
        here = [
            native
            for native in config.natives
            if system in native.ships and native.inside in ('', package)
        ]
        for library in wheel.libraries:
            if not any(fnmatch.fnmatch(library, file) for each in here for file in each.files):
                found.add(f'{package} ({system}): brings {library}, which has no row')
        named = {component for native in here for component in native.components}
        for component in wheel.components:
            if component not in named and (package, component) not in config.no_row:
                found.add(f'{package} ({system}): names {component}, which has no row')
    return sorted(found)


def image_problems(config: Config, dockerfile: Path) -> list[str]:
    """Whether the image is built on the base whose texts were read."""
    if not dockerfile.is_file():
        return []  # RB-22 adds it
    # Only the last stage is distributed
    stages = re.findall(r'(?im)^FROM\s+(?:--\S+\s+)*(\S+)', dockerfile.read_text(encoding='utf-8'))
    if stages and stages[-1] == config.image:
        return []
    return [f'{dockerfile.name}: not built on {config.image}, whose texts are in the notices']


def source_offers(config: Config) -> list[tuple[str, str]]:
    return [(each.matcher.part, each.offer) for each in config.decisions if each.offer]


def offer_problems(config: Config) -> list[str]:
    """Decisions called settled although the source they oblige to isn't offered."""
    return [
        f'{each.matcher.part}: settled, but its source is not offered: {", ".join(each.source_of)}'
        for each in config.decisions
        if each.settled and each.source_of and not each.offer
    ]


def open_points(notices: Notices, config: Config, packs: Path) -> list[str]:
    """What stops a release: the gaps, the decisions, and built-in content that isn't free."""
    found: list[str] = []
    for gap in config.gaps:
        labels = [part.label for part in notices.parts if not part.texts and gap.matches(part)]
        found.append(f'missing: {", ".join(labels) or gap.part}: {gap.why}')
    for decision in config.decisions:
        if not decision.settled:
            found.append(
                f'to decide: {decision.matcher.part}, {" and ".join(decision.licences)}: '
                f'{decision.matcher.why} Requires: {decision.requires}. '
                f'Instead: {decision.instead}.'
            )
        if decision.source_of and not decision.offer:
            found.append(
                f'no source offer: {decision.matcher.part}: {", ".join(decision.source_of)}'
            )
    for path in sorted(packs.glob('*/*/folo-pack.json')):
        pack = json.loads(path.read_text(encoding='utf-8'))
        if not allowed(pack['license'], config.accept):
            found.append(f'built-in pack {pack["id"]} is {pack["license"]}')
    return found


def changes(before: Notices, after: Notices) -> list[str]:
    old, new = set(before.parts), set(after.parts)
    found = [f'- {part.label}' for part in sorted(old - new, key=lambda p: p.label)]
    found += [f'+ {part.label}' for part in sorted(new - old, key=lambda p: p.label)]
    return found or ['the layout or a text']


# ---- A frozen engine


@dataclass(frozen=True)
class Frozen:
    packages: set[tuple[str, str]]  # name and version
    others: set[str]  # files that belong to no package, Python or FOLO
    python: set[str]  # the names of the interpreter's compiled files


def freeze_entries(toc: Any) -> Iterator[tuple[str, str]]:
    """The names and paths in one of PyInstaller's lists, wherever they are in it."""
    if isinstance(toc, list | tuple):
        items = cast(Sequence[Any], toc)
        if len(items) == 3 and all(isinstance(item, str) for item in items):
            if re.fullmatch(r'[A-Z]+', items[2]):
                yield items[0], items[1]
        else:
            for item in items:
                yield from freeze_entries(item)


def read_freeze(build: Path, packages: Sequence[Path], own: Sequence[Path]) -> Frozen:
    """Whose files a freeze took, by the paths PyInstaller noted in its build folder."""
    # What went into the folder, into its library of modules and into the program
    lists = [build / f'{name}-00.toc' for name in ('COLLECT', 'PYZ', 'PKG')]
    if missing := [path.name for path in lists if not path.is_file()]:
        raise NoticesError(f'{build}: not a build folder of PyInstaller, no {missing[0]}')

    def key(path: str | Path) -> str:
        return os.path.normcase(os.path.realpath(path))

    owner: dict[str, tuple[str, str]] = {}
    for dist in metadata.distributions(path=[str(folder) for folder in packages]):
        name = (normal_name(dist.metadata['Name']), dist.version)
        for file in dist.files or ():
            owner[key(Path(str(dist.locate_file(file))))] = name
    ours = tuple(key(folder) + os.sep for folder in (*own, build))
    interpreter = key(sys.base_prefix) + os.sep
    found = Frozen(set(), set(), set())
    entries = [ast.literal_eval(path.read_text(encoding='utf-8')) for path in lists]
    for _, path in freeze_entries(entries):
        if not os.path.isabs(path):
            continue  # a namespace package, an option, or a link inside the folder
        if (package := owner.get(key(path))) is not None:
            found.packages.add(package)
        elif key(path).startswith(interpreter):
            if re.search(r'\.(dll|pyd|so[.\d]*)$', path.lower()):
                found.python.add(re.split(r'[\\/]', path)[-1])
        elif not key(path).startswith(ours):
            found.others.add(path)
    return found


def engine_problems(
    frozen: Frozen,
    system: str,
    notices: Notices,
    wheels: Mapping[tuple[str, str, str], Wheel],
    python_files: Sequence[str],
) -> tuple[list[str], list[str]]:
    """What a freeze has that the notices don't: packages and texts, and other files."""
    found: list[str] = []
    listed = {
        (normal_name(part.name), part.version): part
        for part in notices.parts
        if part.section in (ENGINE, NATIVE) and system in part.ships
    }
    for name, version in sorted(frozen.packages):
        part = listed.get((name, version))
        if name == 'folo-source':
            continue
        if part is None:
            found.append(f'{name} {version}: in the frozen engine, but not in the notices')
        elif part.texts and (name, version, system) in wheels:
            here = {text_id(text) for text in wheels[name, version, system].files.values()}
            if missing := here - set(part.texts):
                found.append(f'{part.label}: {len(missing)} of its texts are not in the notices')
    for name in sorted(frozen.python):
        if not any(fnmatch.fnmatch(name.lower(), pattern) for pattern in python_files):
            found.append(f'{name}: in the frozen engine, but not one of [python] files')
    others = [f'{path}: in the frozen engine, from outside Python' for path in frozen.others]
    return found, sorted(others)


# ---- Commands


def site_packages() -> list[Path]:
    return [Path(path) for path in sys.path if Path(path).name == 'site-packages']


def read_sources(args: argparse.Namespace, config: Config) -> Sources:
    built_by = {native.built_by for native in config.natives if native.built_by}
    lock = tomllib.loads((ROOT / 'uv.lock').read_text(encoding='utf-8'))
    finder = Finder(config.left_out)
    rust = read_rust(config.shipped, sorted(built_by), args.offline)
    page = rust.docs / 'COPYRIGHT-library.html'
    toolchain = tomllib.loads((ROOT / 'rust-toolchain.toml').read_text(encoding='utf-8'))
    npm = json.loads((ROOT / 'ui' / 'package-lock.json').read_text(encoding='utf-8'))
    maps: Path | None = args.ui_maps
    return Sources(
        rust=rust,
        std=std_notices(page.read_text(encoding='utf-8')) if page.is_file() else {},
        lock=lock,
        wheels=installed([*args.wheels, *site_packages()], engine_packages(lock, config), finder),
        npm=npm['packages'],
        bundled=bundled_packages(sorted(maps.rglob('*.js.map'))) if maps else None,
        toolchain=toolchain['toolchain']['channel'],
        finder=finder,
    )


def engine_packages(lock: Mapping[str, Any], config: Config) -> set[str]:
    """The Python packages of a frozen engine, on any system, and the one that freezes it."""
    found = {native.locked for native in config.natives if native.locked}
    for system in set(ENGINES.values()):
        found |= locked_packages(lock, 'folo-source', system).keys()
    return found - set(config.not_frozen)


def report(title: str, lines: Sequence[str]) -> None:
    if lines:
        print(f'{title} ({len(lines)}):')
        for line in lines:
            print(f'  {line}')


def write_or_check(args: argparse.Namespace, config: Config) -> int:
    generate = args.command == 'generate'
    document = NOTICES.read_text(encoding='utf-8')
    head = document.partition(MARKER)[0]
    before = parse(document)
    sources = read_sources(args, config)
    result = assemble(sources, config, before, keep_gaps=not generate)
    wanted = head.rstrip('\n') + '\n\n' + render(result.notices, source_offers(config))
    failures = problems(result.notices, config) + offer_problems(config)
    failures += [
        f'Text {name}: changed by hand in {NOTICES.name}'
        for name, body in before.texts.items()
        if text_id(body) != name and not generate
    ]
    failures += source_problems(config, sources.lock, ROOT)
    failures += sorted(set(sources.finder.unknown))
    failures += program_problems([*sources.rust.programs, *other_programs(ROOT)], config)
    failures += inside_problems(sources.wheels, config)
    failures += image_problems(config, ROOT / 'docker' / 'Dockerfile')
    report(
        'Kept as they are in the file, because their text is not on this computer',
        result.uncompared,
    )
    report('Known gaps whose text is on this computer: run `generate`', result.readable)
    points = open_points(result.notices, config, ROOT / 'packs')
    report('Open before a release', points)
    if generate:
        NOTICES.write_text(wanted, encoding='utf-8', newline='\n')
    elif wanted != document:
        report('Out of date: run `generate`', changes(before, result.notices))
        failures.append(f'{NOTICES.name} is out of date')
    report('Problems', failures)
    return 1 if failures or (points and args.release) else 0


def check_engine(args: argparse.Namespace, config: Config) -> int:
    system = this_system()
    packages = site_packages()
    frozen = read_freeze(args.build, packages, [ROOT / 'source', ROOT / 'specs'])
    notices = parse(NOTICES.read_text(encoding='utf-8'))
    lock = tomllib.loads((ROOT / 'uv.lock').read_text(encoding='utf-8'))
    finder = Finder(config.left_out)
    wheels = installed(packages, engine_packages(lock, config), finder)
    failures, others = engine_problems(frozen, system, notices, wheels, config.python_files)
    failures += sorted(set(finder.unknown))
    if platform.python_version() != config.python:
        wrong = f'Python {platform.python_version()}, but a release takes {config.python}'
        report('This freeze is not one to publish', [wrong])
        failures += [wrong] if args.release else []
    known = any(gap.part == 'system libraries' and system in gap.ships for gap in config.gaps)
    if args.release or not known:
        failures += others
    else:
        report('Files that no notice covers yet', others)
    report('Problems', failures)
    print(f'{len(frozen.packages)} packages in the frozen engine for {system}')
    return 1 if failures else 0


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description='The notices of what FOLO distributes')
    commands = parser.add_subparsers(dest='command', required=True)
    for name, text in (('generate', 'rewrite the file'), ('check', 'fail when it is out of date')):
        command = commands.add_parser(name, help=text)
        command.add_argument('--ui-maps', type=Path, help='a build of ui/ with source maps')
        command.add_argument(
            '--wheels', type=Path, action='append', default=[], help='a folder of more packages'
        )
        command.add_argument('--offline', action='store_true', help='passed to cargo')
        command.add_argument(
            '--release', action='store_true', help='fail on gaps and open decisions too'
        )
    engine = commands.add_parser('engine', help='compare a freeze with the file')
    engine.add_argument('build', type=Path, help="PyInstaller's build folder of the engine")
    engine.add_argument('--release', action='store_true', help='fail on known gaps too')
    args = parser.parse_args(argv)
    try:
        config = load_config()
        return (
            check_engine(args, config) if args.command == 'engine' else write_or_check(args, config)
        )
    except (NoticesError, OSError) as error:
        print(f'notices: {error}', file=sys.stderr)
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
