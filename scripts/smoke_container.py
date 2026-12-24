"""
Smoke test of the controller image (docker/Dockerfile, RB-22 step 5):

    python scripts/smoke_container.py --image folo:ci --source target/debug/folo

It starts the image as docker/compose.bridge.yaml does, on a free port of this
computer's loopback address, and removes the container and its volume
afterwards. It checks that:

- the container gets healthy by its own health check, doesn't run as root and
  serves the UI
- a request without a key or with a wrong one is refused, `folo token show`
  gives a key that works, a `control` key can't make invites, and a rotated key
  stops working
- the log says how to get the key and doesn't hold it
- the source node `--source` (a full `folo`) joins with an invite, takes a
  request through the controller, and links again after the container restarts,
  with its settings kept. With `folo-source` on the PATH the request has to
  reach the source's effect engine.
- the container stops cleanly

`--node <folo>` in place of `--image` runs a controller-only `folo` directly
instead, to try this script without Docker. Everything is on loopback then, where
no key is asked for, so the checks of the keys are left out.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import secrets
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from collections.abc import Callable
from pathlib import Path
from typing import Any, Protocol

START_TIMEOUT = 60.0  # a first start on a CI runner can be slow
STOP_TIMEOUT = 20  # seconds, as in the compose files
NAME = 'Smoke test source'


def check(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit(f'smoke test failed: {message}')


def wait_for(what: str, condition: Callable[[], bool], timeout: float = START_TIMEOUT) -> None:
    deadline = time.monotonic() + timeout
    while not condition():
        check(time.monotonic() < deadline, f'{what} (waited {timeout:.0f} s)')
        time.sleep(0.25)


def free_port() -> int:
    with socket.socket() as listener:
        listener.bind(('127.0.0.1', 0))
        return listener.getsockname()[1]


def run(*command: str | Path, stdin: str | None = None) -> subprocess.CompletedProcess[str]:
    """Runs a command, and keeps its output: it may hold a key."""
    return subprocess.run(
        command,
        input=stdin,
        capture_output=True,
        encoding='utf-8',
        env=clean_environment(),
        timeout=120,
        check=False,
    )


def output(*command: str | Path) -> str:
    done = run(*command)
    check(done.returncode == 0, f'{command[0]} {command[1]}: {done.stderr.strip()}')
    return done.stdout.strip()


def clean_environment() -> dict[str, str]:
    """The environment without FOLO_* variables, so nothing of this computer's node is used."""
    return {name: value for name, value in os.environ.items() if not name.startswith('FOLO_')}


class Controller(Protocol):
    """The controller under test: a container, or a node without Docker."""

    port: int
    asks_for_keys: bool

    def start(self) -> None: ...
    def folo(self, *arguments: str) -> str: ...
    def log(self) -> str: ...
    def restart(self) -> None: ...
    def stop(self) -> None: ...
    def remove(self) -> None: ...


class Container:
    asks_for_keys = True  # a published port is no loopback client

    def __init__(self, image: str) -> None:
        self.image = image
        self.port = free_port()
        self.name = f'folo-smoke-{secrets.token_hex(4)}'

    def start(self) -> None:
        settings = {
            'FOLO_LISTEN_PORT': str(self.port),
            'FOLO_REMOTE_ACCESS_ENABLED': 'on',
            'FOLO_REMOTE_ACCESS_ALLOWED_HOSTS': '127.0.0.1',  # what the invite holds
        }
        command = ['docker', 'run', '--detach', '--name', self.name, '--read-only']
        command += ['--cap-drop', 'ALL', '--security-opt', 'no-new-privileges:true']
        command += ['--publish', f'127.0.0.1:{self.port}:{self.port}']
        command += ['--volume', f'{self.name}:/data']
        for name, value in settings.items():
            command += ['--env', f'{name}={value}']
        output(*command, self.image)
        self.wait_until_healthy()
        self.check_image()

    def inspect(self, template: str) -> str:
        return output('docker', 'inspect', '--format', template, self.name)

    def wait_until_healthy(self) -> None:
        def healthy() -> bool:
            state = self.inspect('{{.State.Status}} {{.State.Health.Status}}')
            check(state.startswith('running'), f'the container is {state}\n{self.log()}')
            return state == 'running healthy'

        # The first check may come only after the interval of 30 s
        wait_for("the container doesn't get healthy", healthy, 90)

    def check_image(self) -> None:
        user = self.inspect('{{.Config.User}}')
        check(user.split(':')[0] not in ('', '0', 'root'), f'the image runs as {user!r}')
        with tempfile.TemporaryDirectory() as folder:
            marker = Path(folder) / 'install-type'
            output('docker', 'cp', f'{self.name}:/opt/folo/install-type', marker)
            check(marker.read_text(encoding='utf-8').strip() == 'docker', 'the install-type marker')
        with urllib.request.urlopen(f'http://127.0.0.1:{self.port}/', timeout=30) as page:
            check(b'assets/' in page.read(), 'the image was built without the UI')

    def folo(self, *arguments: str) -> str:
        return output('docker', 'exec', self.name, 'folo', *arguments)

    def log(self) -> str:
        done = run('docker', 'logs', self.name)
        return done.stdout + done.stderr

    def restart(self) -> None:
        output('docker', 'restart', '-t', str(STOP_TIMEOUT), self.name)
        self.wait_until_healthy()

    def stop(self) -> None:
        output('docker', 'stop', '-t', str(STOP_TIMEOUT), self.name)
        status = self.inspect('{{.State.ExitCode}}')
        check(status == '0', f'the container stopped with {status}')

    def remove(self) -> None:
        run('docker', 'rm', '--force', self.name)
        run('docker', 'volume', 'rm', self.name)


class Node:
    """A `folo` on this computer, on loopback, with a home of its own."""

    asks_for_keys = False

    def __init__(self, program: Path, home: Path, role: str) -> None:
        self.program = program
        self.home = home
        self.role = role
        self.port = free_port()
        self.process: subprocess.Popen[bytes] | None = None

    def start(self) -> None:
        self.home.mkdir(exist_ok=True)
        # Its own process group, so that a console event reaches only the node
        group = subprocess.CREATE_NEW_PROCESS_GROUP if sys.platform == 'win32' else 0
        self.process = subprocess.Popen(
            [self.program, '--home', self.home, '--role', self.role, '--port', str(self.port)],
            cwd=self.home,
            env=clean_environment(),
            stdin=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,  # the log file has it
            creationflags=group,
        )
        wait_for(f'the {self.role} node starts', self.healthy)

    def healthy(self) -> bool:
        check(self.process is not None and self.process.poll() is None, f'it ended\n{self.log()}')
        return self.command('health').returncode == 0

    def command(
        self, *arguments: str, stdin: str | None = None
    ) -> subprocess.CompletedProcess[str]:
        port = [] if arguments[0] == 'token' else ['--port', str(self.port)]
        return run(self.program, '--home', self.home, *arguments, *port, stdin=stdin)

    def folo(self, *arguments: str) -> str:
        done = self.command(*arguments)
        check(done.returncode == 0, f'folo {arguments[0]}: {done.stderr.strip()}')
        return done.stdout.strip()

    def log(self) -> str:
        return (self.home / 'logs' / 'folo.log').read_text(encoding='utf-8')

    def restart(self) -> None:
        self.stop()
        self.start()

    def stop(self) -> None:
        if self.process is None:
            return
        process, self.process = self.process, None
        process.send_signal(
            signal.CTRL_BREAK_EVENT if sys.platform == 'win32' else signal.SIGTERM
        )
        try:
            status = process.wait(STOP_TIMEOUT)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise SystemExit(f"smoke test failed: the {self.role} node doesn't stop") from None
        check(status == 0, f'the {self.role} node stopped with {status}')

    def remove(self) -> None:
        if self.process is not None:
            self.process.kill()
            self.process.wait()


def call(
    port: int, method: str, path: str, key: str | None = None, body: object = None
) -> tuple[int, Any]:
    """A client API request; the status and the JSON answer."""
    request = urllib.request.Request(f'http://127.0.0.1:{port}/api/v1{path}', method=method)
    if key is not None:
        request.add_header('Authorization', f'Bearer {key}')
    if body is not None:
        request.add_header('Content-Type', 'application/json')
        request.data = json.dumps(body).encode()
    try:
        with urllib.request.urlopen(request, timeout=30) as answer:
            status, text = answer.status, answer.read()
    except urllib.error.HTTPError as refused:
        status, text = refused.code, refused.read()
    return status, json.loads(text) if text else None


def expect(answer: tuple[int, Any], status: int, what: str) -> Any:
    # A refusal is shown; an answer isn't, since it may hold a key
    detail = answer[1] if answer[0] >= 400 else ''
    check(answer[0] == status, f'{what}: {answer[0]} instead of {status} {detail}')
    return answer[1]


def check_keys(controller: Controller) -> str:
    """The key flow of a first start; the master admin key."""
    port = controller.port
    key = controller.folo('token', 'show')
    check(key.startswith('folo_c_'), '`folo token show` prints no key')
    log = controller.log()
    check('folo token show' in log, "the log doesn't say how to get the key")
    check('folo_c_' not in log, 'the log holds a key')
    if not controller.asks_for_keys:
        return key

    expect(call(port, 'GET', '/state'), 401, 'without a key')
    expect(call(port, 'GET', '/state', f'folo_c_{"x" * 43}'), 401, 'with a wrong key')
    expect(call(port, 'GET', '/state', key), 200, 'with the admin key')
    client = {'name': 'Smoke test', 'scope': 'control'}
    made = expect(call(port, 'POST', '/clients', key, client), 201, 'a new client')
    expect(call(port, 'GET', '/state', made['key']), 200, 'with a control key')
    refused = call(port, 'POST', '/sources/invites', made['key'], {})
    expect(refused, 403, 'an invite with a control key')

    rotated = controller.folo('token', 'rotate')
    expect(call(port, 'GET', '/state', key), 401, 'with the key from before the rotation')
    expect(call(port, 'GET', '/state', rotated), 200, 'with the rotated key')
    return rotated


def check_source(controller: Controller, key: str, source: Node, has_engine: bool) -> None:
    """A source joins, is managed, and is back after the controller's restart."""
    port = controller.port
    expect(call(port, 'GET', '/sources/local', key), 404, 'the image has no local source')
    invite = expect(call(port, 'POST', '/sources/invites', key, {}), 201, 'an invite')
    joined = source.command('join', '-', stdin=invite['code'])
    check(joined.returncode == 0, f'folo join: {joined.stderr.strip()}')

    def paired() -> list[Any]:
        listed = expect(call(port, 'GET', '/sources', key), 200, 'the sources')
        return [entry for entry in listed['sources'] if entry['public_key']]

    wait_for("the source isn't listed", lambda: len(paired()) == 1)
    path = f'/sources/{paired()[0]["id"]}'

    def reached() -> bool:
        """Whether a request goes over the source's link, and what answers it."""
        status, answer = call(port, 'GET', f'{path}/inputs', key)
        if status == 200:
            return True
        # The source answered that its engine doesn't
        return not has_engine and answer['error']['code'] == 'not_available'

    wait_for("the source can't be reached through the controller", reached)
    settings = expect(call(port, 'GET', path, key), 200, "the source's settings")
    changed = {**settings, 'name': NAME}
    expect(call(port, 'PUT', path, key, changed), 200, "a change of the source's settings")

    controller.restart()
    wait_for("the source doesn't link again after a restart", reached, 90)
    check(paired()[0]['name'] == NAME, "the source's settings weren't kept")
    if controller.asks_for_keys:
        expect(call(port, 'GET', '/state', key), 200, 'with the admin key after a restart')


def main() -> None:
    parser = argparse.ArgumentParser(description='Smoke test of the controller image.')
    under_test = parser.add_mutually_exclusive_group(required=True)
    under_test.add_argument('--image', help='the image to test')
    under_test.add_argument('--node', type=Path, help='a controller-only folo, without Docker')
    parser.add_argument('--source', type=Path, required=True, help='a full folo, for the source')
    arguments = parser.parse_args()
    has_engine = shutil.which('folo-source') is not None

    with tempfile.TemporaryDirectory(prefix='folo-smoke-') as folder:
        work = Path(folder)
        controller: Controller
        if arguments.image:
            controller = Container(arguments.image)
        else:
            controller = Node(arguments.node.resolve(), work / 'controller', 'controller')
        source = Node(arguments.source.resolve(), work / 'source', 'source')
        try:
            controller.start()
            key = check_keys(controller)
            source.start()
            check_source(controller, key, source, has_engine)
            source.stop()
            controller.stop()
            check('folo_c_' not in controller.log(), 'the log holds a key')
        except BaseException:
            for name, node in (('controller', controller), ('source', source)):
                try:
                    lines = re.sub(r'folo_c_[\w-]+', '(key)', node.log()).splitlines()
                except (OSError, subprocess.SubprocessError):
                    continue
                print(f'---- the {name} log', *lines[-60:], sep='\n', file=sys.stderr)
            raise
        finally:
            source.remove()
            controller.remove()
    engine = 'with' if has_engine else 'without'
    print(f'smoke test passed ({engine} an effect engine at the source)')


if __name__ == '__main__':
    main()
