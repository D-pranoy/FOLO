"""
Smoke test of the frozen effect engine (packaging/folo-source.spec, RB-23
step 1), run from the repository:

    uv run python scripts/smoke_frozen_source.py <folo-source executable>

- `migrate-v1` runs, so the bundled schema file is found by the clamper.
- With `--demo`, against a fake node: the engine links, gives its packaged
  version, renders lit frames and ends when the node asks it to restart.
- With `--real-inputs`, also without `--demo`: the media input isn't
  `unavailable`, which is how a module missing from the build shows. This
  captures the computer's sound and reads its players, so it is for CI. On
  Linux it needs a session D-Bus (`dbus-run-session`).
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable, Generator
from contextlib import contextmanager
from importlib import metadata
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from folo_source.publish import frames, link  # noqa: E402
from tests.fake_node import FakeNode  # noqa: E402

TOKEN = 's' * 43
STUDIO = ROOT / 'tests' / 'golden' / 'migration' / 'default' / 'studio.json'
CONFIG_APPLY = ROOT / 'specs' / 'fixtures' / 'config.apply.json'
START_TIMEOUT = 60.0  # a first start on a CI runner can be slow
SETTLE = 2.0  # seconds the inputs run before a --real-inputs engine is stopped


def check(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit(f'smoke test failed: {message}')


def migrate(engine: Path, work: Path) -> None:
    out = work / 'migrated'
    studio = shutil.copy(STUDIO, work)  # the migration leaves a backup beside its source
    subprocess.run([engine, 'migrate-v1', studio, out], cwd=work, check=True, timeout=START_TIMEOUT)
    check((out / 'zones.json').stat().st_size > 0, 'migrate-v1 wrote no zones')


@contextmanager
def linked(engine: Path, work: Path, *flags: str) -> Generator[FakeNode]:
    """The engine running against a fake node, which ends it through `restart` afterwards."""
    node = FakeNode(TOKEN).start()
    env = dict(os.environ, **{link.ENV_URL: node.url, link.ENV_TOKEN: TOKEN})
    process = subprocess.Popen([engine, *flags], cwd=work, env=env)

    def status() -> bool:
        check(process.poll() is None, f'the engine exited with status {process.returncode}')
        return bool(node.notifications('status'))

    try:
        node.wait_for(status, timeout=START_TIMEOUT)
        params = json.loads(CONFIG_APPLY.read_text(encoding='utf-8'))['params']
        params['inputs'].setdefault('media', {})['enabled'] = True
        check(node.request('config.apply', params, 1).get('result') == {}, 'config.apply failed')
        yield node
        check(
            node.request('restart', {'component': 'engine'}, 2).get('result') == {},
            'restart failed',
        )
        check(process.wait(20.0) == 0, f'the engine exited with status {process.returncode}')
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        node.stop()


def lit_frame(node: FakeNode) -> Callable[[], bool]:
    return lambda: any(
        frames.decode_surface_frame(f).pixels.any() for f in node.received(link.TYPE_SURFACE)
    )


def demo(engine: Path, work: Path) -> None:
    with linked(engine, work, '--demo') as node:
        version = node.hellos[0]['node']['version']
        expected = str(metadata.version('folo-source')).split('+')[0]
        check(version == expected, f'the engine says version {version}, not {expected}')
        node.wait_for(lit_frame(node), timeout=20.0)


def real_inputs(engine: Path, work: Path) -> None:
    with linked(engine, work) as node:

        def media_state() -> str | None:
            seen = node.notifications('media')
            state = seen[-1]['params']['state'] if seen else 'starting'
            return None if state == 'starting' else state

        state = node.wait_for(media_state, timeout=20.0)
        check(state != 'unavailable', 'the media input is unavailable: a module is missing')
        # Let the inputs finish starting before the restart. One run on a Windows
        # runner without a sound device crashed (0xC0000005) when it was stopped
        # milliseconds after config.apply; the cause isn't known.
        time.sleep(SETTLE)


def main() -> None:
    parser = argparse.ArgumentParser(description='Smoke test of the frozen effect engine.')
    parser.add_argument('engine', type=Path, help='the frozen folo-source executable')
    parser.add_argument('--real-inputs', action='store_true', help='see above; for CI')
    args = parser.parse_args()
    engine = args.engine.resolve()
    if sys.platform == 'win32':
        engine = engine.with_suffix('.exe')
    check(engine.is_file(), f'{engine} is not there')
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        work = Path(folder)
        migrate(engine, work)
        demo(engine, work)
        if args.real_inputs:
            real_inputs(engine, work)
    print('the frozen engine passed')


if __name__ == '__main__':
    main()
