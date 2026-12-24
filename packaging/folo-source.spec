# PyInstaller spec for the effect engine (RB-23 step 1): a one-dir build of
# `folo-source`, which the node runs from beside itself or the PATH (ADR-0034
# D9). CI builds it and runs scripts/smoke_frozen_source.py on it.
#
#   uv sync --locked --group packaging
#   uv run pyinstaller --noconfirm packaging/folo-source.spec
#   uv run python scripts/smoke_frozen_source.py dist/folo-source/folo-source
#
# Some imports PyInstaller can't see or may miss: cffi's backend and parser
# (the audio captures declare their C types when imported), on Windows the
# winrt packages of the media sessions, and on Linux dbus-fast's modules for
# MPRIS. The media inputs only report themselves unavailable when one of those
# is missing, so the smoke test checks that they aren't. Linux uses the
# system's libpulse, which isn't bundled.

import sys
from pathlib import Path

from PyInstaller.utils.hooks import collect_submodules, copy_metadata

ROOT = Path(SPECPATH).parent  # noqa: F821 - defined by PyInstaller

datas = [
    # The clamper reads the schema bundle at run time, beside its own module
    (str(ROOT / 'specs' / 'generated' / 'folo.schema.json'), 'folo_source/contracts'),
    # The engine tells its node its version from the package's metadata
    *copy_metadata('folo-source'),
]
hiddenimports = []
if sys.platform in ('win32', 'linux'):
    hiddenimports += ['_cffi_backend', *collect_submodules('pycparser')]
if sys.platform == 'win32':
    hiddenimports += collect_submodules('winrt')
if sys.platform == 'linux':
    hiddenimports += collect_submodules('dbus_fast')

a = Analysis(  # noqa: F821
    [str(ROOT / 'source' / 'folo_source' / '__main__.py')],
    pathex=[str(ROOT / 'source')],
    datas=datas,
    hiddenimports=hiddenimports,
    excludes=['tkinter'],
    noarchive=False,
)
pyz = PYZ(a.pure)  # noqa: F821
exe = EXE(  # noqa: F821
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,
    name='folo-source',
    console=True,
)


def shipped(name):
    """Of a package's metadata: METADATA and licences. The other files are the installer's,
    and some hold paths of the computer the package was built or installed on."""
    _, found, file = name.replace('\\', '/').partition('.dist-info/')
    return not found or file == 'METADATA' or file.startswith(('licenses/', 'LICENSE'))


# Left out here and not in `datas`, because PyInstaller also adds the engine's own
# metadata by itself: it sees that the engine asks for its version.
files = [entry for entry in a.datas if shipped(entry[0])]
coll = COLLECT(exe, a.binaries, files, name='folo-source')  # noqa: F821
