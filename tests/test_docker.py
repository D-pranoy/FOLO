"""
The controller image's files (RB-22, ADR-0055), without building the image:
what they repeat from elsewhere in the repository is the same there. CI builds
and runs the image (scripts/smoke_container.py).
"""

from __future__ import annotations

import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCKERFILE = (ROOT / 'docker' / 'Dockerfile').read_text(encoding='utf-8')
IGNORE = (ROOT / '.dockerignore').read_text(encoding='utf-8')
COMPOSE = {
    name: (ROOT / 'docker' / name).read_text(encoding='utf-8')
    for name in ('compose.yaml', 'compose.bridge.yaml')
}


def instructions(name: str) -> list[str]:
    """The arguments of every `name` instruction, continued lines joined."""
    joined = DOCKERFILE.replace('\\\n', ' ')
    return re.findall(rf'^{name} (.+)$', joined, re.MULTILINE)


def test_base_images_are_pinned_by_digest():
    images = [line.split(' AS ')[0].split()[-1] for line in instructions('FROM')]
    assert len(images) == 3
    for image in images:
        assert re.fullmatch(r'\S+:\S+@sha256:[0-9a-f]{64}', image), image


def test_the_rust_version_is_the_pinned_one():
    pinned = tomllib.loads((ROOT / 'rust-toolchain.toml').read_text(encoding='utf-8'))
    assert f' rust:{pinned["toolchain"]["channel"]}-alpine' in f' {instructions("FROM")[1]}'


def test_what_is_copied_from_the_repository_reaches_the_build():
    allowed = {line[1:] for line in IGNORE.splitlines() if line.startswith('!')}
    copied = {
        source
        for line in instructions('COPY')
        if '--from' not in line
        for source in line.split()[:-1]
    }
    for source in copied:
        path = source.rstrip('/')
        assert (ROOT / path).exists(), source
        assert any(path == entry or path.startswith(f'{entry}/') for entry in allowed), source


def test_the_image_is_a_controller_that_isnt_root():
    environment = instructions('ENV')[0]
    for setting in ('FOLO_HOME=/data', 'FOLO_ROLE=controller', 'FOLO_LOCAL_SOURCE_ENABLED=off'):
        assert setting in environment
    # Remote access is for the compose files to turn on (ADR-0055 D6)
    assert 'REMOTE_ACCESS' not in environment
    assert instructions('USER') == ['65532:65532']
    # The marker's id is in docs/specs/update-manifest.md#install-type-marker
    assert 'echo docker > /out/opt/folo/install-type' in DOCKERFILE


def test_both_compose_files_run_the_same_locked_down_container():
    shared = ('read_only: true', 'cap_drop: [ALL]', "'no-new-privileges:true'", '- data:/data')
    for name, text in COMPOSE.items():
        for line in shared:
            assert line in text, f'{name}: {line}'
        assert "FOLO_REMOTE_ACCESS_ENABLED: 'on'" in text, name
        assert "FOLO_LISTEN_PORT: '${FOLO_PORT:-8777}'" in text, name
    assert 'network_mode: host' in COMPOSE['compose.yaml']
    # An invite holds the port the node listens on, so it is one number (ADR-0055 D7)
    ports = re.findall(r"^      - '(.+)'$", COMPOSE['compose.bridge.yaml'], re.MULTILINE)
    # With an IPv4 address in front: on IPv6 Docker hides the clients (D9)
    assert ports == ['${FOLO_BIND:-0.0.0.0}:${FOLO_PORT:-8777}:${FOLO_PORT:-8777}']


def test_ci_runs_the_image_with_both_compose_files_and_an_engine():
    workflow = (ROOT / '.github' / 'workflows' / 'ci.yml').read_text(encoding='utf-8')
    assert 'for file in docker/compose.yaml docker/compose.bridge.yaml; do' in workflow
    assert '--source target/debug/folo --require-engine' in workflow
    # A run that left something out ends in another line
    assert """test "$(cat smoke.txt)" = 'smoke test passed'""" in workflow


def test_the_bridge_settings_keep_every_command_on_the_bridge():
    text = (ROOT / 'docker' / 'bridge.env').read_text(encoding='utf-8')
    settings = dict(re.findall(r'^([A-Z_]+)=(.*)$', text, re.MULTILINE))
    assert settings['COMPOSE_FILE'] == 'compose.bridge.yaml'
    # What the bridge file asks for, and nothing it doesn't read
    read = set(re.findall(r'\$\{([A-Z_]+)', COMPOSE['compose.bridge.yaml']))
    assert {'FOLO_HOST', 'FOLO_BIND'} <= settings.keys() <= read | {'COMPOSE_FILE'}
    # The copy holds a person's own addresses
    assert '/docker/.env' in (ROOT / '.gitignore').read_text(encoding='utf-8').splitlines()
