"""
The headless and portable archives of a release (RB-23 step 6, ADR-0018 D3), put
together from programs that are already built. The layout is in
docs/architecture/platform-and-packaging.md#archives. Standard library only.
These installs update themselves (docs/specs/archive-install.md): a launcher starts
the version in versions/.

    python scripts/archives.py build --type linux-headless --arch x64 --version 1.2.0 \\
        --node target/release/folo --agent target/release/folo-capture \\
        --launcher target/release/folo-launcher --engine dist/folo-source --out dist/release
    python scripts/archives.py check dist/release/folo_1.2.0_linux_x64.tar.gz
    python scripts/archives.py sums dist/release

- `build` writes one archive, and checks it before it gets its name. The same
  inputs give the same bytes: times come from SOURCE_DATE_EPOCH, or else are
  1980-01-01, the first date a zip can hold.
- `check` reads an archive and fails on anything the layout doesn't have, and on a
  program that needs a library neither in it nor in packaging/*/libraries.txt.
  It sees the libraries that the system loads at the start. It doesn't see
  delay-loaded DLLs, libraries that a program loads while it runs (libpulse,
  libEGL), or that a library is there but too old (glibc's symbol versions).
- `libraries` does that last check for programs that are in no archive yet.
- `sums` writes SHA256SUMS for every file in a folder, as `sha256sum -c` reads it.
  It refuses a folder with folders in it.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import json
import os
import posixpath
import re
import shutil
import stat
import struct
import sys
import tarfile
import time
import zipfile
from collections.abc import Collection, Iterator, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
from typing import IO

ROOT = Path(__file__).resolve().parent.parent
LIBRARIES = {  # by whether it is for Windows
    windows: ROOT / 'packaging' / system / 'libraries.txt'
    for windows, system in ((False, 'linux'), (True, 'windows'))
}
SUMS = 'SHA256SUMS'
MARKER = 'install-type'
PORTABLE = 'portable.ini'
LAUNCHER = 'launcher.json'
SCHEMA = '_internal/folo_source/contracts/folo.schema.json'
FIRST_ZIP_TIME = 315532800  # 1980-01-01T00:00:00Z
HEADER = 4096  # bytes of a program that are read to see what it was built for

PORTABLE_TEXT = """\
; This file makes FOLO portable: while it is here, FOLO keeps its settings and
; data in the folder "data" beside it.
"""

# The version of a release (ADR-0019 D2)
VERSION = r'(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-beta\.(?:0|[1-9]\d*))?'

# What the freeze puts into `_internal/` (packaging/folo-source.spec). A new
# dependency of the engine is added here; anything else is a stray file.
PACKAGES = r'(?:dbus_fast|lz4|numpy|numpy\.libs|PIL|pillow\.libs|websockets|winrt)'
INTERNAL = {
    windows: re.compile(
        '|'.join(
            (
                r'base_library\.zip',
                r'folo_source/contracts/folo\.schema\.json',
                r'[A-Za-z0-9_.]+-[^/]+\.dist-info/(?:METADATA|LICENSE[^/]*|licenses/.+)',
                *extensions,
            )
        )
    )
    for windows, extensions in {
        True: (r'[^/]+\.(?:pyd|dll)', PACKAGES + r'/(?:.+/)?[^/]+\.(?:pyd|dll)'),
        False: (
            r'(?:python3\.\d+/)?(?:lib-dynload/)?[^/]+\.so(?:\.[0-9.]+)?',
            PACKAGES + r'/(?:.+/)?[^/]+\.so(?:\.[0-9.]+)?',
        ),
    }.items()
}
# The compiled modules and libraries among them
MODULE = re.compile(r'.+\.(?:pyd|dll|so(?:\.[0-9.]+)?)', re.I)
# A folder of the computer that built it, in a text file
LOCAL_PATH = re.compile(rb'file:/|/(?:home|Users)/[^/\s]+/|[A-Za-z]:[\\/]+Users[\\/]')
# Names and characters that Windows can't have, which updates refuse on every system
RESERVED = re.compile(
    r'(?:aux|con|nul|prn|(?:com|lpt)[0-9\xb9\xb2\xb3]) *(?:\..*)?'
    r'|.*[<>:"|?*\\\x00-\x1f].*|.*[. ]',
    re.I,
)

# e_machine of an ELF program, Machine of a PE program
ELF_MACHINES = {'x64': 62, 'arm64': 183}
PE_MACHINES = {'x64': 0x8664}


class ArchiveError(Exception):
    """The archive can't be built, or isn't what the layout says."""


@dataclass(frozen=True)
class Kind:
    """An install type that ships as an archive (docs/specs/update-manifest.md)."""

    id: str
    name: str  # with {version} and {arch}
    arches: tuple[str, ...]
    windows: bool
    portable: bool = False

    @property
    def suffix(self) -> str:
        return '.zip' if self.windows else '.tar.gz'

    def folder(self, version: str, arch: str) -> str:
        """The one folder in the archive: the archive's name without its suffix."""
        return self.name.format(version=version, arch=arch)

    def file(self, version: str, arch: str) -> str:
        return self.folder(version, arch) + self.suffix

    @property
    def programs(self) -> tuple[str, ...]:
        """The node, its engine and its capture agent, which it finds beside itself."""
        end = '.exe' if self.windows else ''
        return tuple(name + end for name in ('folo', 'folo-source', 'folo-capture'))

    @property
    def version_files(self) -> dict[str, bytes]:
        """The files beside the node that don't depend on what was built."""
        return {
            'LICENSE': (ROOT / 'LICENSE').read_bytes(),
            'THIRD_PARTY_NOTICES': (ROOT / 'THIRD_PARTY_NOTICES').read_bytes(),
            MARKER: f'{self.id}\n'.encode(),
        }

    @property
    def top_files(self) -> dict[str, bytes]:
        """The files that stay in the archive's folder, whatever version runs."""
        files: dict[str, bytes] = {}
        if self.portable:
            files[PORTABLE] = PORTABLE_TEXT.encode()
        if not self.windows:
            linux = ROOT / 'packaging' / 'linux'
            for path in (
                'systemd/user/folo.service',
                'systemd/system/folo-controller.service',
                'sysusers.d/folo.conf',
            ):
                files[path] = (linux / path).read_bytes()
        return files

    def launcher_file(self, version: str) -> bytes:
        """`launcher.json` of a first install (docs/specs/archive-install.md)."""
        content = {'format': 1, 'program': self.programs[0], 'current': version}
        return (json.dumps(content, indent=2) + '\n').encode()


KINDS = {
    kind.id: kind
    for kind in (
        Kind('linux-headless', 'folo_{version}_linux_{arch}', ('x64', 'arm64'), windows=False),
        Kind('windows-headless', 'folo_{version}_windows_{arch}', ('x64',), windows=True),
        Kind(
            'windows-portable',
            'FOLO_{version}_{arch}-portable',
            ('x64',),
            windows=True,
            portable=True,
        ),
    )
}


@dataclass(frozen=True)
class Member:
    """One file or link of an archive. Folders aren't listed: only files make them."""

    data: Path | bytes = b''
    mode: int = 0o644
    link: str | None = None  # a symbolic link's target


def version_folder(version: str) -> str:
    """Where a version's files are; an update adds a folder and never touches the rest."""
    return f'versions/{version}/'


def parse_name(name: str) -> tuple[Kind, str, str]:
    """The kind, version and architecture an archive's file name gives."""
    for kind in KINDS.values():
        for arch in kind.arches:
            pattern = re.escape(kind.file('@', arch)).replace('@', f'({VERSION})')
            if match := re.fullmatch(pattern, name):
                return kind, match[1], arch
    raise ArchiveError(f'{name}: not the name of a release archive')


def check_program(name: str, head: bytes, kind: Kind, arch: str) -> None:
    """Fails unless `head` starts a 64-bit program or library for the archive's system."""
    machine: int | None = None
    if kind.windows:
        wanted = PE_MACHINES[arch]
        if head[:2] == b'MZ' and len(head) >= 0x40:
            at: int = struct.unpack_from('<I', head, 0x3C)[0]
            if head[at : at + 4] == b'PE\0\0' and len(head) >= at + 6:
                machine = struct.unpack_from('<H', head, at + 4)[0]
    else:
        wanted = ELF_MACHINES[arch]
        # 64-bit and little-endian
        if head[:6] == b'\x7fELF\x02\x01' and len(head) >= 20:
            machine = struct.unpack_from('<H', head, 18)[0]
    if machine != wanted:
        system = 'Windows' if kind.windows else 'Linux'
        raise ArchiveError(f'{name}: not a program for {system} {arch}')


def elf_libraries(data: bytes) -> list[str]:
    """The shared libraries an ELF file asks the loader for, as `readelf -d` lists them."""
    table: int = struct.unpack_from('<Q', data, 32)[0]
    size, count = struct.unpack_from('<HH', data, 54)
    headers = [struct.unpack_from('<IIQQQQ', data, table + i * size) for i in range(count)]
    loaded = [(address, at, length) for kind, _, at, address, _, length in headers if kind == 1]
    entries: list[tuple[int, int]] = []
    for kind, _, at, _, _, length in headers:
        if kind == 2:  # PT_DYNAMIC
            entries += struct.iter_unpack('<qQ', data[at : at + length // 16 * 16])
    # The list ends at the first DT_NULL
    ends = next((i for i, (tag, _) in enumerate(entries) if tag == 0), len(entries))
    needed = [value for tag, value in entries[:ends] if tag == 1]  # DT_NEEDED
    if not needed:
        return []
    names = next(value for tag, value in entries[:ends] if tag == 5)  # DT_STRTAB, an address
    start = next(at + names - a for a, at, length in loaded if a <= names < a + length)
    return [read_name(data, start + value) for value in needed]


def pe_libraries(data: bytes) -> list[str]:
    """The DLLs a 64-bit Windows program or module needs to start, in lower case."""
    header: int = struct.unpack_from('<I', data, 0x3C)[0]
    sections, optional_size = struct.unpack_from('<H12xH', data, header + 6)
    optional = header + 24
    if struct.unpack_from('<H', data, optional)[0] != 0x20B:
        raise ValueError
    if struct.unpack_from('<I', data, optional + 108)[0] < 2:
        return []
    imports: int = struct.unpack_from('<I', data, optional + 120)[0]
    if not imports:
        return []
    table = optional + optional_size
    parts = [struct.unpack_from('<IIII', data, table + 40 * i + 8) for i in range(sections)]

    def at(address: int) -> int:
        return next(raw + address - a for _, a, size, raw in parts if a <= address < a + size)

    names: list[str] = []
    entry = at(imports)
    while name := struct.unpack_from('<I', data, entry + 12)[0]:
        names.append(read_name(data, at(name)).lower())
        entry += 20
    return names


def read_name(data: bytes, start: int) -> str:
    return data[start : data.index(b'\0', start)].decode('ascii')


def needed_libraries(name: str, data: bytes) -> tuple[str, ...]:
    """The libraries a program or module links.

    Not among them: delay-loaded DLLs, and what it loads by name while it runs.
    """
    read = {b'\x7fE': elf_libraries, b'MZ': pe_libraries}.get(data[:2])
    try:
        return tuple(read(data)) if read else ()
    except (struct.error, StopIteration, ValueError) as error:
        raise ArchiveError(f'{name}: a broken program file') from error


def declared_libraries(windows: bool) -> frozenset[str]:
    """What the system brings on Windows, and what every package depends on on Linux."""
    lines = LIBRARIES[windows].read_text(encoding='utf-8').splitlines()
    return frozenset(line.split()[0] for line in lines if line and not line.startswith('#'))


def check_link(path: str, target: str) -> str:
    """Where a link inside the archive leads, which must be inside it too."""
    leads = posixpath.normpath(posixpath.join(posixpath.dirname(path), target))
    if posixpath.isabs(target) or leads == '..' or leads.startswith('../'):
        raise ArchiveError(f'{path}: links outside the archive, to {target}')
    return leads


def engine_members(engine: Path) -> Iterator[tuple[str, Member]]:
    """The frozen engine's folder, as PyInstaller left it, links included."""
    for folder, folders, files in os.walk(engine):
        for name in sorted(folders) + sorted(files):
            path = Path(folder, name)
            inside = path.relative_to(engine).as_posix()
            if path.is_symlink():
                target = os.readlink(path).replace(os.sep, '/')
                check_link(inside, target)
                yield inside, Member(link=target)
            elif path.is_file():
                executable = path.stat().st_mode & 0o111
                yield inside, Member(path, 0o755 if executable else 0o644)


@dataclass(frozen=True)
class Programs:
    """What was built."""

    node: Path
    engine: Path  # the frozen engine's folder
    agent: Path
    launcher: Path  # what people and services start; it is named like the node


def collect(kind: Kind, arch: str, version: str, built: Programs) -> dict[str, Member]:
    """Everything that goes into the archive, by its path in the archive's folder."""
    node_name, engine_name, _ = kind.programs
    if not built.engine.is_dir():
        raise ArchiveError(f'{built.engine}: no folder of a frozen engine')
    beside = dict(engine_members(built.engine))
    if engine_name not in beside:
        raise ArchiveError(f'{built.engine}: has no {engine_name}')
    if unknown := sorted({path.split('/')[0] for path in beside} - {engine_name, '_internal'}):
        raise ArchiveError(f'{built.engine}: unexpected {", ".join(unknown)}')
    programs = (built.node, built.engine / engine_name, built.agent)
    beside |= {n: Member(path, 0o755) for n, path in zip(kind.programs, programs, strict=True)}
    beside |= {name: Member(data) for name, data in kind.version_files.items()}
    top = {name: Member(data) for name, data in kind.top_files.items()}
    members = {f'{version_folder(version)}{name}': member for name, member in beside.items()} | top
    members[node_name] = Member(built.launcher, 0o755)
    members[LAUNCHER] = Member(kind.launcher_file(version))
    programs = (*programs, built.launcher)
    for program in programs:
        if not program.is_file():
            raise ArchiveError(f'{program}: no such file')
        with program.open('rb') as file:
            check_program(str(program), file.read(HEADER), kind, arch)
    return dict(sorted(members.items()))


def source_time(environ: Mapping[str, str] = os.environ) -> int:
    """The time every member gets (https://reproducible-builds.org/specs/source-date-epoch/)."""
    text = environ.get('SOURCE_DATE_EPOCH', '')
    if not text:
        return FIRST_ZIP_TIME
    if not text.isdecimal():
        raise ArchiveError(f'SOURCE_DATE_EPOCH: not a number of seconds: {text}')
    return max(int(text), FIRST_ZIP_TIME)


def write_tar(path: Path, folder: str, members: Mapping[str, Member], when: int) -> None:
    with (
        path.open('wb') as raw,
        gzip.GzipFile('', 'wb', 9, raw, mtime=when) as packed,
        tarfile.open(fileobj=packed, mode='w', format=tarfile.PAX_FORMAT) as tar,
    ):
        for name, member in members.items():
            info = tarfile.TarInfo(f'{folder}/{name}')
            info.mtime = when
            info.uname = info.gname = 'root'
            if member.link is not None:
                info.type, info.linkname, info.mode = tarfile.SYMTYPE, member.link, 0o777
                tar.addfile(info)
                continue
            info.mode = member.mode
            if isinstance(member.data, bytes):
                info.size = len(member.data)
                tar.addfile(info, io.BytesIO(member.data))
            else:
                info.size = member.data.stat().st_size
                with member.data.open('rb') as file:
                    tar.addfile(info, file)


def write_zip(path: Path, folder: str, members: Mapping[str, Member], when: int) -> None:
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as archive:
        for name, member in members.items():
            if member.link is not None:
                raise ArchiveError(f'{name}: a zip for Windows takes no links')
            info = zipfile.ZipInfo(f'{folder}/{name}', time.gmtime(when)[:6])
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3  # the same bytes wherever it is built
            info.external_attr = (stat.S_IFREG | member.mode) << 16
            with archive.open(info, 'w') as out:
                if isinstance(member.data, bytes):
                    out.write(member.data)
                else:
                    with member.data.open('rb') as file:
                        shutil.copyfileobj(file, out)


def build(kind: Kind, arch: str, version: str, built: Programs, out: Path) -> Path:
    """Writes the archive into `out` and gives its path."""
    if arch not in kind.arches:
        raise ArchiveError(f'{kind.id}: not built for {arch}')
    if not re.fullmatch(VERSION, version):
        raise ArchiveError(f'{version}: not a release version (1.2.0 or 1.2.0-beta.1)')
    members = collect(kind, arch, version, built)
    when = source_time()
    out.mkdir(parents=True, exist_ok=True)
    path = out / kind.file(version, arch)
    # A name of its own until it is checked: a failed build leaves no archive
    part = out / f'.{path.name}.part'
    try:
        write = write_zip if kind.windows else write_tar
        write(part, kind.folder(version, arch), members, when)
        check(part, path.name)
        part.replace(path)
    finally:
        part.unlink(missing_ok=True)
    return path


@dataclass(frozen=True)
class Found:
    """A member as `check` reads it."""

    head: bytes
    sha256: str
    mode: int
    link: str | None = None
    needed: tuple[str, ...] = ()  # the libraries a program or module links
    local_path: str | None = None  # a folder of the building computer, in a text file


def read_member(name: str, file: IO[bytes], mode: int) -> Found:
    data = file.read()
    path = None if b'\0' in data[:HEADER] else LOCAL_PATH.search(data)
    return Found(
        data[:HEADER],
        hashlib.sha256(data).hexdigest(),
        mode,
        needed=needed_libraries(name, data),
        local_path=path[0].decode('utf-8', 'replace') if path else None,
    )


def read_tar(path: Path) -> Iterator[tuple[str, Found]]:
    with tarfile.open(path, 'r:gz') as tar:
        for info in tar:
            if info.uid or info.gid:
                raise ArchiveError(f'{info.name}: not owned by root')
            if info.issym():
                yield info.name, Found(b'', '', info.mode, info.linkname)
                continue
            file = tar.extractfile(info) if info.isreg() else None
            if file is None:
                raise ArchiveError(f'{info.name}: neither a file nor a symbolic link')
            yield info.name, read_member(info.name, file, info.mode)


def read_zip(path: Path) -> Iterator[tuple[str, Found]]:
    with zipfile.ZipFile(path) as archive:
        for info in archive.infolist():
            mode = info.external_attr >> 16
            if not stat.S_ISREG(mode):
                raise ArchiveError(f'{info.filename}: not a file')
            with archive.open(info) as file:
                yield info.filename, read_member(info.filename, file, stat.S_IMODE(mode))


def read_archive(path: Path, kind: Kind, folder: str) -> dict[str, Found]:
    """The members by their path in the archive's one folder, with names every system takes."""
    found: dict[str, Found] = {}
    seen: set[str] = set()
    for full, member in (read_zip if kind.windows else read_tar)(path):
        top, _, inside = full.partition('/')
        parts = inside.split('/')
        if top != folder or any(part in ('', '.', '..') for part in parts):
            raise ArchiveError(f'{full}: outside the folder {folder}')
        if any(RESERVED.fullmatch(part) for part in parts):
            raise ArchiveError(f'{full}: a name that Windows does not take')
        # Windows would write two names that differ only in case into one file
        if (key := inside.lower() if kind.windows else inside) in seen:
            raise ArchiveError(f'{full}: in the archive twice')
        seen.add(key)
        found[inside] = member
    return found


def check_links(found: Mapping[str, Found], inside_of: str) -> None:
    """Every link leads to something in the version's own folder, and through no other link."""
    links = {name for name, member in found.items() if member.link is not None}
    folders = {str(parent) for name in found for parent in PurePosixPath(name).parents}
    for name in found:
        if links & {str(parent) for parent in PurePosixPath(name).parents}:
            raise ArchiveError(f'{name}: stored below a link')
    for name in links:
        target = found[name].link or ''
        leads = check_link(name, target)
        # `link/..` isn't the folder the text says
        at = PurePosixPath(name).parent
        for part in PurePosixPath(target).parts:
            if str(at) in links:
                raise ArchiveError(f'{name}: links through another link, {target}')
            at = at.parent if part == '..' else at / part
        if not leads.startswith(inside_of) or (leads not in found and leads not in folders):
            raise ArchiveError(f'{name}: links to {target}, which is not there')


def check_libraries(found: Mapping[str, Found], programs: Collection[str], windows: bool) -> None:
    """Nothing needs a library that is neither in the archive nor certain to be there.

    The engine's modules find those in `_internal/`. The programs don't: the
    engine looks there only once it runs, the others never do.
    """
    folder = str.lower if windows else str
    bundled = {folder(PurePosixPath(name).name) for name in found}
    declared = declared_libraries(windows)
    for name, member in sorted(found.items()):
        brought = declared
        if name not in programs:
            brought |= bundled
        elif windows:  # which looks beside the program first
            parent = PurePosixPath(name).parent
            brought |= {n.name.lower() for n in map(PurePosixPath, found) if n.parent == parent}
        missing = {
            library
            for library in set(member.needed) - brought
            # The Universal C Runtime and the system's API sets, from Windows 10 on
            if not (windows and library.startswith(('api-ms-win-', 'ext-ms-win-')))
        }
        if missing:
            listed = LIBRARIES[windows].relative_to(ROOT).as_posix()
            raise ArchiveError(
                f'{name}: needs {", ".join(sorted(missing))}, '
                f'which is neither in the archive nor in {listed}'
            )


def check(path: Path, name: str | None = None) -> None:
    """Fails unless the archive has the layout of its name, or of `name`."""
    kind, version, arch = parse_name(name or path.name)
    found = read_archive(path, kind, kind.folder(version, arch))

    beside = version_folder(version)
    programs = [*(beside + program for program in kind.programs), kind.programs[0]]
    fixed = {beside + name: data for name, data in kind.version_files.items()} | kind.top_files
    fixed[LAUNCHER] = kind.launcher_file(version)
    internal = f'{beside}_internal/'

    if missing := sorted({*programs, *fixed, beside + SCHEMA} - set(found)):
        raise ArchiveError(f'missing: {", ".join(missing)}')
    if unknown := sorted(
        name
        for name in found
        if name not in programs
        and name not in fixed
        and not (
            name.startswith(internal)
            and INTERNAL[kind.windows].fullmatch(name.removeprefix(internal))
        )
    ):
        raise ArchiveError(f'not in the layout: {", ".join(unknown)}')
    for inside, data in fixed.items():
        if found[inside].sha256 != hashlib.sha256(data).hexdigest():
            raise ArchiveError(f'{inside}: not the content it should have')
    for program in programs:
        check_program(program, found[program].head, kind, arch)
    for inside, member in found.items():
        if inside not in fixed and member.local_path:
            raise ArchiveError(f'{inside}: holds a local path, {member.local_path}')
        if member.link is None and member.mode not in (0o644, 0o755):
            raise ArchiveError(f'{inside}: has the mode {member.mode:o}')
        if inside in programs and member.mode != 0o755:
            raise ArchiveError(f'{inside}: not executable')
    check_links(found, beside)
    for inside, member in found.items():
        if member.link is None and MODULE.fullmatch(inside.removeprefix(internal)):
            check_program(inside, member.head, kind, arch)
    check_libraries(found, programs, kind.windows)


def write_sums(folder: Path) -> Path:
    """Writes SHA256SUMS for every file in the folder, sorted by name."""
    lines: list[str] = []
    for path in sorted(folder.iterdir(), key=lambda p: p.name):
        # A release's files have no folders: one here would go without checksums
        if not path.is_file():
            raise ArchiveError(f'{path}: not a file; put every file into {folder} itself')
        if path.name != SUMS:
            with path.open('rb') as file:
                lines.append(f'{hashlib.file_digest(file, "sha256").hexdigest()}  {path.name}\n')
    if not lines:
        raise ArchiveError(f'{folder}: has no files')
    out = folder / SUMS
    out.write_text(''.join(lines), encoding='utf-8', newline='\n')
    return out


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description='The headless and portable archives of a release')
    commands = parser.add_subparsers(dest='command', required=True)
    build_args = commands.add_parser('build', help='put an archive together')
    build_args.add_argument('--type', required=True, choices=sorted(KINDS))
    build_args.add_argument('--arch', required=True, choices=sorted(ELF_MACHINES))
    build_args.add_argument('--version', required=True, help='without a "v"')
    build_args.add_argument('--node', required=True, type=Path, help='the folo program')
    build_args.add_argument('--agent', required=True, type=Path, help='the folo-capture program')
    build_args.add_argument(
        '--engine', required=True, type=Path, help='the frozen engine, a folder'
    )
    build_args.add_argument(
        '--launcher',
        type=Path,
        required=True,
        help='the folo-launcher program',
    )
    build_args.add_argument('--out', required=True, type=Path, help='the folder to write into')
    check_args = commands.add_parser('check', help='check the layout of archives')
    check_args.add_argument('archives', nargs='+', type=Path)
    libraries_args = commands.add_parser(
        'libraries', help='check what programs link, before they are in an archive'
    )
    libraries_args.add_argument('programs', nargs='+', type=Path)
    sums_args = commands.add_parser('sums', help='write SHA256SUMS')
    sums_args.add_argument('folder', type=Path)
    args = parser.parse_args(argv)
    try:
        if args.command == 'build':
            print(
                build(
                    KINDS[args.type],
                    args.arch,
                    args.version,
                    Programs(args.node, args.engine, args.agent, args.launcher),
                    args.out,
                )
            )
        elif args.command == 'check':
            for path in args.archives:
                try:
                    check(path)
                except (ArchiveError, tarfile.TarError, zipfile.BadZipFile, OSError) as error:
                    raise ArchiveError(f'{path}: {error}') from error
                print(f'{path}: ok')
        elif args.command == 'libraries':
            for path in args.programs:
                data = path.read_bytes()
                needed = needed_libraries(str(path), data)
                print(f'{path}: {" ".join(needed)}')
                program = {str(path): Found(b'', '', 0o755, needed=needed)}
                check_libraries(program, program, data.startswith(b'MZ'))
        else:
            print(write_sums(args.folder))
    except (ArchiveError, OSError) as error:
        print(f'archives: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
