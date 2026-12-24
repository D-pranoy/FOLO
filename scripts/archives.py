"""
The headless and portable archives of a release (RB-23 step 6, ADR-0018 D3), put
together from programs that are already built. The layout is in
docs/architecture/platform-and-packaging.md#archives. Standard library only.

    python scripts/archives.py build --type linux-headless --arch x64 --version 1.2.0 \\
        --node target/release/folo --agent target/release/folo-capture \\
        --engine dist/folo-source --out dist/release
    python scripts/archives.py check dist/release/folo_1.2.0_linux_x64.tar.gz
    python scripts/archives.py sums dist/release

- `build` writes one archive, and checks it before it gets its name. The same
  inputs give the same bytes: times come from SOURCE_DATE_EPOCH, or else are
  1980-01-01, the first date a zip can hold.
- `check` reads an archive and fails on anything the layout doesn't have.
- `sums` writes SHA256SUMS for every file in a folder, as `sha256sum -c` reads it.
  It refuses a folder with folders in it.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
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
from collections.abc import Iterator, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
from typing import IO

ROOT = Path(__file__).resolve().parent.parent
SUMS = 'SHA256SUMS'
MARKER = 'install-type'
PORTABLE = 'portable.ini'
SCHEMA = '_internal/folo_source/contracts/folo.schema.json'
FIRST_ZIP_TIME = 315532800  # 1980-01-01T00:00:00Z
HEADER = 4096  # bytes of a program that are read to see what it was built for

PORTABLE_TEXT = """\
; This file makes FOLO portable: while it is here, FOLO keeps its settings and
; data in the folder "data" beside it.
"""

# The version of a release (ADR-0019 D2)
VERSION = r'(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-beta\.(?:0|[1-9]\d*))?'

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
    def extras(self) -> dict[str, bytes]:
        """The files that don't depend on what was built."""
        files = {
            'LICENSE': (ROOT / 'LICENSE').read_bytes(),
            'THIRD_PARTY_NOTICES': (ROOT / 'THIRD_PARTY_NOTICES').read_bytes(),
            MARKER: f'{self.id}\n'.encode(),
        }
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


def parse_name(name: str) -> tuple[Kind, str, str]:
    """The kind, version and architecture an archive's file name gives."""
    for kind in KINDS.values():
        for arch in kind.arches:
            pattern = re.escape(kind.file('@', arch)).replace('@', f'({VERSION})')
            if match := re.fullmatch(pattern, name):
                return kind, match[1], arch
    raise ArchiveError(f'{name}: not the name of a release archive')


def check_program(name: str, head: bytes, kind: Kind, arch: str) -> None:
    """Fails unless `head` starts a program for the archive's system and architecture."""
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


def collect(kind: Kind, arch: str, node: Path, engine: Path, agent: Path) -> dict[str, Member]:
    """Everything that goes into the archive, by its path in the archive's folder."""
    _, engine_name, _ = kind.programs
    if not engine.is_dir():
        raise ArchiveError(f'{engine}: no folder of a frozen engine')
    members = dict(engine_members(engine))
    if engine_name not in members:
        raise ArchiveError(f'{engine}: has no {engine_name}')
    if unknown := sorted({path.split('/')[0] for path in members} - {engine_name, '_internal'}):
        raise ArchiveError(f'{engine}: unexpected {", ".join(unknown)}')
    for name, program in zip(kind.programs, (node, engine / engine_name, agent), strict=True):
        if not program.is_file():
            raise ArchiveError(f'{program}: no such file')
        with program.open('rb') as file:
            check_program(str(program), file.read(HEADER), kind, arch)
        members[name] = Member(program, 0o755)
    for name, data in kind.extras.items():
        members[name] = Member(data)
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


def build(
    kind: Kind, arch: str, version: str, node: Path, engine: Path, agent: Path, out: Path
) -> Path:
    """Writes the archive into `out` and gives its path."""
    if arch not in kind.arches:
        raise ArchiveError(f'{kind.id}: not built for {arch}')
    if not re.fullmatch(VERSION, version):
        raise ArchiveError(f'{version}: not a release version (1.2.0 or 1.2.0-beta.1)')
    members = collect(kind, arch, node, engine, agent)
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


def read_member(file: IO[bytes], mode: int) -> Found:
    head = file.read(HEADER)
    digest = hashlib.sha256(head)
    while block := file.read(1 << 20):
        digest.update(block)
    return Found(head, digest.hexdigest(), mode)


def read_tar(path: Path) -> Iterator[tuple[str, Found]]:
    with tarfile.open(path, 'r:gz') as tar:
        for info in tar:
            if info.issym():
                yield info.name, Found(b'', '', info.mode, info.linkname)
                continue
            file = tar.extractfile(info) if info.isreg() else None
            if file is None:
                raise ArchiveError(f'{info.name}: neither a file nor a symbolic link')
            if info.uid or info.gid:
                raise ArchiveError(f'{info.name}: not owned by root')
            yield info.name, read_member(file, info.mode)


def read_zip(path: Path) -> Iterator[tuple[str, Found]]:
    with zipfile.ZipFile(path) as archive:
        for info in archive.infolist():
            mode = info.external_attr >> 16
            if not stat.S_ISREG(mode):
                raise ArchiveError(f'{info.filename}: not a file')
            with archive.open(info) as file:
                yield info.filename, read_member(file, stat.S_IMODE(mode))


def check(path: Path, name: str | None = None) -> None:
    """Fails unless the archive has the layout of its name, or of `name`."""
    kind, version, arch = parse_name(name or path.name)
    folder = kind.folder(version, arch)
    found: dict[str, Found] = {}
    seen: set[str] = set()
    for full, member in (read_zip if kind.windows else read_tar)(path):
        top, _, inside = full.partition('/')
        parts = inside.split('/')
        if top != folder or '\\' in full or any(part in ('', '.', '..') for part in parts):
            raise ArchiveError(f'{full}: outside the folder {folder}')
        # Windows would write two names that differ only in case into one file
        if (key := inside.lower() if kind.windows else inside) in seen:
            raise ArchiveError(f'{full}: in the archive twice')
        seen.add(key)
        found[inside] = member

    extras = kind.extras
    expected = {*kind.programs, *extras}
    if missing := sorted((expected | {SCHEMA}) - set(found)):
        raise ArchiveError(f'missing: {", ".join(missing)}')
    if unknown := sorted(p for p in found if p not in expected and not p.startswith('_internal/')):
        raise ArchiveError(f'not in the layout: {", ".join(unknown)}')
    for inside, data in extras.items():
        if found[inside].sha256 != hashlib.sha256(data).hexdigest():
            raise ArchiveError(f'{inside}: not the content it should have')
    for program in kind.programs:
        check_program(program, found[program].head, kind, arch)

    folders = {str(parent) for p in found for parent in PurePosixPath(p).parents}
    for inside, member in found.items():
        if member.link is not None:
            leads = check_link(inside, member.link)
            if leads not in found and leads not in folders:
                raise ArchiveError(f'{inside}: links to {member.link}, which is not there')
        elif member.mode not in (0o644, 0o755):
            raise ArchiveError(f'{inside}: has the mode {member.mode:o}')
        elif inside in kind.programs and member.mode != 0o755:
            raise ArchiveError(f'{inside}: not executable')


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
    build_args.add_argument('--out', required=True, type=Path, help='the folder to write into')
    check_args = commands.add_parser('check', help='check the layout of archives')
    check_args.add_argument('archives', nargs='+', type=Path)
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
                    args.node,
                    args.engine,
                    args.agent,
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
        else:
            print(write_sums(args.folder))
    except (ArchiveError, OSError) as error:
        print(f'archives: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
