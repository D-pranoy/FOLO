"""
scripts/archives.py: the headless and portable archives (RB-23 step 6), built from
stand-ins for the programs. CI builds one from the real ones as well.
"""

from __future__ import annotations

import configparser
import gzip
import hashlib
import io
import json
import re
import struct
import subprocess
import sys
import tarfile
import zipfile
from collections.abc import Callable
from pathlib import Path

import pytest

from scripts import archives
from scripts.archives import KINDS, ArchiveError, Kind, Programs

# Where a version's files are in the archives below
V = 'versions/1.2.0'
LINUX = KINDS['linux-headless']
HEADLESS = KINDS['windows-headless']
PORTABLE = KINDS['windows-portable']


def elf(machine: int, *needed: str, address: int = 0x1000) -> bytes:
    """A 64-bit ELF file with no code: its headers and the libraries it needs."""
    names, offsets = b'\0', list[int]()
    for name in needed:
        offsets.append(len(names))
        names += name.encode() + b'\0'
    at = 64 + 2 * 56  # after the ELF header and two program headers
    entries = [(1, offset) for offset in offsets] + [(5, address + at), (0, 0)]
    dynamic = b''.join(struct.pack('<qQ', *entry) for entry in entries)
    size = at + len(names) + len(dynamic)
    header = b'\x7fELF\x02\x01\x01'.ljust(16, b'\0')
    header += struct.pack('<HHIQQQIHHHHHH', 3, machine, 1, 0, 64, 0, 0, 64, 56, 2, 0, 0, 0)
    for kind, start, length in ((1, 0, size), (2, at + len(names), len(dynamic))):
        where = address + start
        header += struct.pack('<IIQQQQQQ', kind, 4, start, where, where, length, length, 8)
    return header + names + dynamic


def pe(machine: int, *needed: str) -> bytes:
    """A 64-bit Windows program with no code: its headers and the DLLs it needs."""
    names, offsets = b'', list[int]()
    table = 20 * (len(needed) + 1)
    for name in needed:
        offsets.append(0x1000 + table + len(names))
        names += name.encode() + b'\0'
    imports = b''.join(struct.pack('<12xII', offset, 0) for offset in offsets) + bytes(20)
    data = imports + names
    optional = struct.pack('<H106xI', 0x20B, 16) + struct.pack('<8xII', 0x1000, table)
    optional = optional.ljust(240, b'\0')
    header = b'MZ'.ljust(0x3C, b'\0') + struct.pack('<I', 0x40)
    header += b'PE\0\0' + struct.pack('<HH12xHH', machine, 1, len(optional), 0x22) + optional
    start = len(header) + 40
    header += struct.pack('<8sIIII16x', b'.rdata', len(data), 0x1000, len(data), start)
    return header + data


def program(kind: Kind, arch: str) -> bytes:
    return (
        pe(archives.PE_MACHINES[arch], 'KERNEL32.dll')
        if kind.windows
        else elf(archives.ELF_MACHINES[arch], 'libc.so.6')
    )


class Built:
    """Stand-ins for the three programs, as their builds leave them."""

    def __init__(self, folder: Path, kind: Kind, arch: str = 'x64') -> None:
        self.kind, self.arch = kind, arch
        node, engine, agent = kind.programs
        self.engine = folder / 'folo-source'
        self.node, self.agent, self.out = folder / node, folder / agent, folder / 'out'
        self.write(node)
        self.write(agent)
        self.write(f'folo-source/{engine}')
        self.launcher = folder / 'folo-launcher'
        self.launcher.write_bytes(program(kind, arch) + b'launcher')
        self.module = '_internal/numpy/core.' + ('pyd' if kind.windows else 'so')
        for name in (archives.SCHEMA, self.module):
            self.add(name)

    def add(self, name: str, data: bytes | None = None) -> None:
        """A file of the frozen engine; a module, by its name, is one for this system."""
        if data is None:
            data = program(self.kind, self.arch) if archives.MODULE.fullmatch(name) else b'{}'
        path = self.engine / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

    def write(self, name: str) -> None:
        path = self.engine.parent / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(program(self.kind, self.arch) + name.encode())

    def build(self, version: str = '1.2.0', arch: str | None = None) -> Path:
        built = Programs(self.node, self.engine, self.agent, self.launcher)
        return archives.build(self.kind, arch or self.arch, version, built, self.out)


def contents(path: Path) -> dict[str, bytes]:
    if path.suffix == '.zip':
        with zipfile.ZipFile(path) as archive:
            return {name: archive.read(name) for name in archive.namelist()}
    out: dict[str, bytes] = {}
    with tarfile.open(path) as tar:
        for info in tar:
            file = tar.extractfile(info)
            assert file is not None
            out[info.name] = file.read()
    return out


@pytest.mark.parametrize(
    ('kind', 'arch', 'name'),
    [
        (LINUX, 'x64', 'folo_1.2.0_linux_x64.tar.gz'),
        (LINUX, 'arm64', 'folo_1.2.0_linux_arm64.tar.gz'),
        (HEADLESS, 'x64', 'folo_1.2.0_windows_x64.zip'),
        (PORTABLE, 'x64', 'FOLO_1.2.0_x64-portable.zip'),
    ],
)
def test_the_layout(tmp_path: Path, kind: Kind, arch: str, name: str) -> None:
    built = Built(tmp_path, kind, arch)
    path = built.build()
    assert path.name == name
    assert [p.name for p in path.parent.iterdir()] == [name]
    archives.check(path)

    folder = name.removesuffix('.zip').removesuffix('.tar.gz')
    files = {name.removeprefix(f'{folder}/'): data for name, data in contents(path).items()}
    end = '.exe' if kind.windows else ''
    beside = {
        f'folo{end}',
        f'folo-source{end}',
        f'folo-capture{end}',
        built.module,
        archives.SCHEMA,
        'LICENSE',
        'THIRD_PARTY_NOTICES',
        'install-type',
    }
    top = {f'folo{end}', 'launcher.json'}
    if kind is PORTABLE:
        top.add('portable.ini')
    if kind is LINUX:
        top |= {
            'systemd/user/folo.service',
            'systemd/system/folo-controller.service',
            'sysusers.d/folo.conf',
        }
    assert set(files) == top | {f'{V}/{inside}' for inside in beside}
    assert files[f'{V}/install-type'].decode() == f'{kind.id}\n'
    # The launcher has the node's name, and starts the node of its version
    assert files[f'folo{end}'] == built.launcher.read_bytes()
    assert files[f'{V}/folo{end}'] == built.node.read_bytes()
    assert json.loads(files['launcher.json']) == {
        'format': 1,
        'program': f'folo{end}',
        'current': '1.2.0',
    }


def test_the_ids_are_the_nodes_install_types() -> None:
    rust = (archives.ROOT / 'crates/folo-update/src/install.rs').read_text(encoding='utf-8')
    assert set(KINDS) <= set(re.findall(r'=> "([a-z-]+)"', rust))
    assert f'MARKER_FILE: &str = "{archives.MARKER}"' in rust


def test_the_programs_are_executable_and_root_owns_everything(tmp_path: Path) -> None:
    with tarfile.open(Built(tmp_path, LINUX).build()) as tar:
        members = {info.name.partition('/')[2]: info for info in tar}
    for name in ('folo', *(f'{V}/{program}' for program in LINUX.programs)):
        assert members[name].mode == 0o755
    assert members['launcher.json'].mode == members[f'{V}/LICENSE'].mode == 0o644
    assert {(m.uid, m.gid, m.uname) for m in members.values()} == {(0, 0, 'root')}


@pytest.mark.parametrize('kind', [LINUX, HEADLESS])
def test_the_same_inputs_give_the_same_bytes(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, kind: Kind
) -> None:
    monkeypatch.setenv('SOURCE_DATE_EPOCH', '1800000000')
    first, second = Built(tmp_path / 'a', kind), Built(tmp_path / 'b', kind)
    assert first.build().read_bytes() == second.build().read_bytes()


def test_source_date_epoch() -> None:
    assert archives.source_time({}) == archives.FIRST_ZIP_TIME
    assert archives.source_time({'SOURCE_DATE_EPOCH': '1800000000'}) == 1800000000
    assert archives.source_time({'SOURCE_DATE_EPOCH': '0'}) == archives.FIRST_ZIP_TIME
    with pytest.raises(ArchiveError, match='SOURCE_DATE_EPOCH'):
        archives.source_time({'SOURCE_DATE_EPOCH': 'today'})


@pytest.mark.parametrize('version', ['v1.2.0', '1.2', '01.2.0', '1.2.0-rc.1', '1.2.0/../x', ''])
def test_a_version_that_no_release_has(tmp_path: Path, version: str) -> None:
    with pytest.raises(ArchiveError, match='not a release version'):
        Built(tmp_path, LINUX).build(version)


def test_a_beta(tmp_path: Path) -> None:
    path = Built(tmp_path, LINUX).build('1.2.0-beta.3')
    assert archives.parse_name(path.name) == (LINUX, '1.2.0-beta.3', 'x64')


def test_an_architecture_that_is_not_built(tmp_path: Path) -> None:
    with pytest.raises(ArchiveError, match='not built for arm64'):
        Built(tmp_path, HEADLESS).build(arch='arm64')


def test_a_program_for_another_machine(tmp_path: Path) -> None:
    built = Built(tmp_path, LINUX, 'arm64')
    with pytest.raises(ArchiveError, match='not a program for Linux x64'):
        built.build(arch='x64')
    built.agent.write_bytes(pe(0x8664))
    with pytest.raises(ArchiveError, match=r'folo-capture: not a program for Linux arm64'):
        built.build()
    assert not built.out.exists()


def test_a_program_that_is_missing(tmp_path: Path) -> None:
    built = Built(tmp_path, LINUX)
    built.agent.unlink()
    with pytest.raises(ArchiveError, match='folo-capture: no such file'):
        built.build()


def test_an_engine_without_its_schema_leaves_no_archive(tmp_path: Path) -> None:
    built = Built(tmp_path, LINUX)
    (built.engine / archives.SCHEMA).unlink()
    with pytest.raises(ArchiveError, match=r'missing: .*folo\.schema\.json'):
        built.build()
    assert list(built.out.iterdir()) == []


def test_an_engine_with_a_file_the_layout_does_not_know(tmp_path: Path) -> None:
    built = Built(tmp_path, LINUX)
    (built.engine / 'install-type').write_text('deb')
    with pytest.raises(ArchiveError, match='unexpected install-type'):
        built.build()


@pytest.mark.skipif(sys.platform == 'win32', reason='links need a privilege on Windows')
def test_links_of_the_engine(tmp_path: Path) -> None:
    built = Built(tmp_path, LINUX)
    link = built.engine / '_internal' / 'core.so'
    link.symlink_to('numpy/core.so')
    path = built.build()
    with tarfile.open(path) as tar:
        info = tar.getmember(f'folo_1.2.0_linux_x64/{V}/_internal/core.so')
        assert (info.issym(), info.linkname) == (True, 'numpy/core.so')
    link.unlink()
    link.symlink_to('../../../secret')
    with pytest.raises(ArchiveError, match='links outside'):
        built.build()


def repack(
    path: Path, change: Callable[[tarfile.TarInfo, bytes], tuple[tarfile.TarInfo, bytes]]
) -> None:
    """Writes the tar again with `change` applied to every member."""
    with tarfile.open(path) as tar:
        members = [(info, (tar.extractfile(info) or io.BytesIO()).read()) for info in tar]
    with tarfile.open(path, 'w:gz') as tar:
        for info, data in members:
            info, data = change(info, data)
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))


@pytest.mark.parametrize(
    ('name', 'attribute', 'value', 'message'),
    [
        ('LICENSE', 'name', 'elsewhere/LICENSE', 'outside the folder'),
        ('LICENSE', 'name', 'folo_1.2.0_linux_x64/../LICENSE', 'outside the folder'),
        ('LICENSE', 'name', 'folo_1.2.0_linux_x64/studio.json', 'missing: .*/LICENSE'),
        ('LICENSE', 'name', 'folo_1.2.0_linux_x64/aux.txt', 'Windows does not take'),
        (
            '_internal/numpy/core.so',
            'name',
            f'folo_1.2.0_linux_x64/{V}/x',
            f'not in the layout: {V}/x',
        ),
        ('_internal/numpy/core.so', 'name', 'folo_1.2.0_linux_x64/folo', 'twice'),
        ('_internal/numpy/core.so', 'mode', 0o4755, 'mode 4755'),
        ('_internal/numpy/core.so', 'uid', 1000, 'not owned by root'),
        ('_internal/numpy/core.so', 'type', tarfile.FIFOTYPE, 'neither a file'),
        ('folo', 'mode', 0o644, 'folo: not executable'),
    ],
)
def test_check_refuses(
    tmp_path: Path, name: str, attribute: str, value: str | int | bytes, message: str
) -> None:
    path = Built(tmp_path, LINUX).build()

    def change(info: tarfile.TarInfo, data: bytes) -> tuple[tarfile.TarInfo, bytes]:
        if info.name == f'folo_1.2.0_linux_x64/{V}/{name}':
            setattr(info, attribute, value)
            if attribute == 'type':
                data = b''
        return info, data

    repack(path, change)
    with pytest.raises(ArchiveError, match=message):
        archives.check(path)


def test_check_refuses_a_link_of_another_owner(tmp_path: Path) -> None:
    path = Built(tmp_path, LINUX).build()
    owner = 0

    def change(info: tarfile.TarInfo, data: bytes) -> tuple[tarfile.TarInfo, bytes]:
        if info.name.endswith('core.so'):
            info.type, info.linkname = tarfile.SYMTYPE, '../folo_source/contracts/folo.schema.json'
            info.uid, data = owner, b''
        return info, data

    repack(path, change)
    archives.check(path)
    owner = 1000
    repack(path, change)
    with pytest.raises(ArchiveError, match=r'core\.so: not owned by root'):
        archives.check(path)


@pytest.mark.parametrize('target', ['../../../x', '/etc/passwd', 'missing'])
def test_check_refuses_a_link(tmp_path: Path, target: str) -> None:
    path = Built(tmp_path, LINUX).build()

    def change(info: tarfile.TarInfo, data: bytes) -> tuple[tarfile.TarInfo, bytes]:
        if info.name.endswith('core.so'):
            info.type, info.linkname, data = tarfile.SYMTYPE, target, b''
        return info, data

    repack(path, change)
    with pytest.raises(ArchiveError, match='links'):
        archives.check(path)


def add_members(path: Path, *members: tuple[str, str | bytes]) -> None:
    """Writes the tar again with more files, or links where the content is a text."""
    with tarfile.open(path) as tar:
        old = [(info, (tar.extractfile(info) or io.BytesIO()).read()) for info in tar]
    with tarfile.open(path, 'w:gz') as tar:
        for info, data in old:
            tar.addfile(info, io.BytesIO(data))
        for name, content in members:
            info = tarfile.TarInfo(f'folo_1.2.0_linux_x64/{name}')
            if isinstance(content, str):
                info.type, info.linkname = tarfile.SYMTYPE, content
                tar.addfile(info)
            else:
                info.size = len(content)
                tar.addfile(info, io.BytesIO(content))


def test_check_refuses_links_that_only_look_right(tmp_path: Path) -> None:
    inside = f'{V}/_internal/numpy'
    path = Built(tmp_path / 'a', LINUX).build()
    # As a text it leads to core.so, but through d it leads outside
    add_members(path, (f'{inside}/a/d.so', '../..'), (f'{inside}/a/l.so', 'd.so/../numpy/core.so'))
    with pytest.raises(ArchiveError, match='links through another link'):
        archives.check(path)
    path = Built(tmp_path / 'b', LINUX).build()
    add_members(path, (f'{inside}/d.so', '../numpy'), (f'{inside}/d.so/x.so', b''))
    with pytest.raises(ArchiveError, match='stored below a link'):
        archives.check(path)


@pytest.mark.parametrize(
    'name',
    [
        'folo_source-1.2.0.dist-info/direct_url.json',
        'folo_source-1.2.0.dist-info/uv_cache.json',
        'folo_source-1.2.0.dist-info/RECORD',
        'numpy-2.5.4.dist-info/DELVEWHEEL',
        '.env',
        '.git/config',
        'numpy/.env',
        'numpy/tests/test_core.py',
        'folo_source/cli.py',
        'studio.json',
        'surprise/module.so',
        'setuptools/_vendor/jaraco/text/Lorem ipsum.txt',
    ],
)
@pytest.mark.parametrize('kind', [LINUX, HEADLESS])
def test_a_stray_file_of_the_freeze(tmp_path: Path, kind: Kind, name: str) -> None:
    built = Built(tmp_path, kind)
    built.add(f'_internal/{name}')
    with pytest.raises(ArchiveError, match=f'not in the layout: {V}/_internal/{re.escape(name)}'):
        built.build()
    assert list(built.out.iterdir()) == []


def test_what_the_freeze_makes(tmp_path: Path) -> None:
    both = [
        'base_library.zip',
        'folo_source-0.0.1.dev274+gf54e686a1.dist-info/METADATA',
        'numpy-2.5.4.dist-info/licenses/numpy/random/LICENSE.md',
        'websockets-17.3.dist-info/METADATA',
    ]
    windows = ['python313.dll', '_ssl.pyd', 'numpy.libs/msvcp140-a4.dll', 'winrt/_winrt.pyd']
    linux = [
        'libpython3.13.so.1.0',
        'libstdc++.so.6',
        '_cffi_backend.cpython-313-x86_64-linux-gnu.so',
        'python3.13/lib-dynload/_ssl.cpython-313-x86_64-linux-gnu.so',
        'numpy.libs/libgfortran-040039e1.so.5.0.0',
        'dbus_fast/_private/marshaller.cpython-313-x86_64-linux-gnu.so',
    ]
    for kind, names in ((HEADLESS, both + windows), (LINUX, both + linux)):
        built = Built(tmp_path / kind.id, kind)
        for name in names:
            built.add(f'_internal/{name}')
        built.build()


@pytest.mark.parametrize(
    'text',
    [
        b'{"url":"file:///D:/Projects/FOLO"}',
        b'/home/runner/work/FOLO',
        b'C:\\Users\\someone\\FOLO',
        b'/Users/someone/FOLO',
    ],
)
def test_a_local_path_in_a_text_file(tmp_path: Path, text: bytes) -> None:
    built = Built(tmp_path, LINUX)
    built.add('_internal/numpy-2.5.4.dist-info/METADATA', b'Home: ' + text)
    with pytest.raises(ArchiveError, match='METADATA: holds a local path'):
        built.build()


def test_needed_libraries() -> None:
    needed = ('libssl.so.3', 'libc.so.6')
    assert archives.needed_libraries('x', elf(62, *needed)) == needed
    assert archives.needed_libraries('x', elf(62)) == ()
    dlls = ('KERNEL32.dll', 'VCRUNTIME140.dll')
    assert archives.needed_libraries('x', pe(0x8664, *dlls)) == ('kernel32.dll', 'vcruntime140.dll')
    assert archives.needed_libraries('x', b'text') == ()
    with pytest.raises(ArchiveError, match='x: a broken program file'):
        archives.needed_libraries('x', elf(62, *needed)[:150])


def test_a_program_that_needs_an_undeclared_library(tmp_path: Path) -> None:
    built = Built(tmp_path, LINUX)
    built.node.write_bytes(elf(62, 'libc.so.6', 'libssl.so.3', 'libcrypto.so.3'))
    built.build()
    built.node.write_bytes(elf(62, 'libc.so.6', 'libssl.so.4'))
    with pytest.raises(ArchiveError, match=r'folo: needs libssl\.so\.4, which is neither'):
        built.build()
    # The engine brings some of its libraries along
    built.node.write_bytes(elf(62, 'libc.so.6'))
    built.add(built.module, elf(62, 'libopenblas.so.0'))
    with pytest.raises(ArchiveError, match=r'core\.so: needs libopenblas\.so\.0'):
        built.build()
    built.add('_internal/numpy.libs/libopenblas.so.0', elf(62))
    built.build()
    # That doesn't help a program: it starts before it looks there
    built.node.write_bytes(elf(62, 'libopenblas.so.0'))
    with pytest.raises(ArchiveError, match=r'folo: needs libopenblas\.so\.0'):
        built.build()


def test_a_windows_program_that_needs_the_visual_c_runtime(tmp_path: Path) -> None:
    built = Built(tmp_path, HEADLESS)
    system = ('KERNEL32.dll', 'api-ms-win-crt-heap-l1-1-0.dll')
    built.node.write_bytes(pe(0x8664, *system))
    # The engine brings the runtime for its own modules, which helps nobody else
    built.add('_internal/VCRUNTIME140.dll', pe(0x8664, *system))
    built.add(built.module, pe(0x8664, 'vcruntime140.dll'))
    built.build()
    built.node.write_bytes(pe(0x8664, *system, 'VCRUNTIME140.dll'))
    with pytest.raises(ArchiveError, match=r'folo\.exe: needs vcruntime140\.dll, which is neither'):
        built.build()


ELF32 = b'\x7fELF\x01\x01\x01'.ljust(18, b'\0') + struct.pack('<H', 3) + bytes(100)


@pytest.mark.parametrize(
    ('kind', 'data'),
    [
        (LINUX, b''),
        (LINUX, b'/* a linker script */'),
        (LINUX, ELF32),
        (LINUX, elf(archives.ELF_MACHINES['arm64'])),
        (LINUX, pe(archives.PE_MACHINES['x64'])),
        (HEADLESS, b''),
        (HEADLESS, pe(0xAA64)),
        (HEADLESS, pe(0x14C)),
        (HEADLESS, elf(archives.ELF_MACHINES['x64'])),
    ],
)
def test_a_module_that_python_could_not_load(tmp_path: Path, kind: Kind, data: bytes) -> None:
    built = Built(tmp_path, kind)
    built.add(built.module, data)
    system = 'Windows' if kind.windows else 'Linux'
    with pytest.raises(ArchiveError, match=rf'numpy/core\.\w+: not a program for {system} x64'):
        built.build()
    assert list(built.out.iterdir()) == []


def test_the_controllers_unit_never_stops_trying() -> None:
    unit = archives.ROOT / 'packaging/linux/systemd/system/folo-controller.service'
    settings = configparser.ConfigParser(strict=False, interpolation=None)
    settings.read_string(unit.read_text(encoding='utf-8'))
    assert settings['Unit']['StartLimitIntervalSec'] == '0'
    assert settings['Service']['Restart'] == 'on-failure'
    # Only these two won't get better by themselves
    assert settings['Service']['RestartPreventExitStatus'] == '2 3'


def test_the_libraries_command(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    agent = tmp_path / 'folo-capture'
    agent.write_bytes(elf(62, 'libc.so.6', 'libpipewire-0.3.so.0'))
    assert archives.main(['libraries', str(agent)]) == 0
    assert capsys.readouterr().out == f'{agent}: libc.so.6 libpipewire-0.3.so.0\n'
    agent.write_bytes(elf(62, 'libpipewire-0.4.so.0'))
    assert archives.main(['libraries', str(agent)]) == 1
    assert 'needs libpipewire-0.4.so.0' in capsys.readouterr().err


def test_the_packages_depend_on_the_declared_libraries() -> None:
    lines = archives.LIBRARIES[False].read_text(encoding='utf-8').splitlines()
    rows = [line.split() for line in lines if line and not line.startswith('#')]
    assert archives.declared_libraries(windows=False) == {row[0] for row in rows}
    pkgbuild = (archives.ROOT / 'packaging/arch/PKGBUILD').read_text(encoding='utf-8')
    depends = re.search(r'^depends=\((.*?)^\)', pkgbuild, re.S | re.M)
    assert depends is not None
    arch = set(re.findall(r"'([^']+)'", depends[1]))
    page = archives.ROOT / 'docs/architecture/platform-and-packaging.md'
    page_text = page.read_text(encoding='utf-8')
    for _, for_arch, for_debian, for_fedora in rows:
        assert for_arch in arch
        assert f'`{for_arch}`' in page_text
        assert f'`{for_debian}`' in page_text
        assert f'`{for_fedora}`' in page_text


def test_check_wants_the_launcher(tmp_path: Path) -> None:
    built = Built(tmp_path, LINUX)
    path = built.build()
    version = json.dumps({'format': 1, 'program': 'folo', 'current': '1.1.0'}).encode()
    repack(path, lambda i, d: (i, version if i.name.endswith('launcher.json') else d))
    with pytest.raises(ArchiveError, match=r'launcher\.json: not the content'):
        archives.check(path)

    # The version's files alone, as an update may hold them, are no first install
    def flat(info: tarfile.TarInfo, data: bytes) -> tuple[tarfile.TarInfo, bytes]:
        info.name = info.name.replace(f'/{V}/', '/')
        return info, data

    path = built.build()
    with tarfile.open(path) as tar:
        names = [name.partition('/')[2] for name in tar.getnames()]
    assert 'launcher.json' in names
    repack(path, flat)
    with pytest.raises(ArchiveError, match='twice'):
        archives.check(path)

    built.launcher.write_bytes(b'#!/bin/sh')
    with pytest.raises(ArchiveError, match='folo-launcher: not a program'):
        built.build()


def test_sums_refuses_a_folder(tmp_path: Path) -> None:
    (tmp_path / 'a.deb').write_bytes(b'a')
    archives.write_sums(tmp_path)
    archives.write_sums(tmp_path)  # its own file doesn't count
    (tmp_path / 'SHA256SUMS').unlink()
    (tmp_path / 'rpm').mkdir()
    (tmp_path / 'rpm' / 'b.rpm').write_bytes(b'b')
    with pytest.raises(ArchiveError, match='rpm: not a file'):
        archives.write_sums(tmp_path)
    assert not (tmp_path / 'SHA256SUMS').exists()


def test_check_refuses_another_marker(tmp_path: Path) -> None:
    path = Built(tmp_path, LINUX).build()
    repack(path, lambda i, d: (i, b'aur\n' if i.name.endswith('/install-type') else d))
    with pytest.raises(ArchiveError, match='install-type: not the content'):
        archives.check(path)


def test_check_refuses_two_names_windows_takes_for_one(tmp_path: Path) -> None:
    path = Built(tmp_path, HEADLESS).build()
    with zipfile.ZipFile(path, 'a') as archive:
        info = zipfile.ZipInfo(f'folo_1.2.0_windows_x64/{V}/FOLO.EXE')
        info.external_attr = 0o100644 << 16
        archive.writestr(info, b'')
    with pytest.raises(ArchiveError, match='twice'):
        archives.check(path)


def test_the_command_line(tmp_path: Path) -> None:
    built = Built(tmp_path, PORTABLE)
    command = [sys.executable, str(archives.ROOT / 'scripts' / 'archives.py')]
    programs = [
        '--node',
        built.node,
        '--agent',
        built.agent,
        '--launcher',
        built.launcher,
        '--engine',
        built.engine,
    ]
    options = ['--type', 'windows-portable', '--arch', 'x64', '--version', '1.2.0']
    subprocess.run([*command, 'build', *options, *programs, '--out', built.out], check=True)
    path = built.out / 'FOLO_1.2.0_x64-portable.zip'
    subprocess.run([*command, 'check', path], check=True)
    subprocess.run([*command, 'sums', built.out], check=True)
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    assert (built.out / 'SHA256SUMS').read_bytes() == f'{digest}  {path.name}\n'.encode()

    broken = built.out / 'folo_1.2.0_linux_x64.tar.gz'
    broken.write_bytes(gzip.compress(b'not a tar'))
    failed = subprocess.run([*command, 'check', broken], capture_output=True, text=True)
    assert failed.returncode == 1
    assert failed.stderr.startswith('archives: ')
    assert 'Traceback' not in failed.stderr
