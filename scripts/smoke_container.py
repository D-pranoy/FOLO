"""
Smoke test of the controller image (docker/Dockerfile, RB-22 step 5):

    python scripts/smoke_container.py --image folo:ci --compose docker/compose.yaml \\
        --source target/debug/folo --require-engine

It starts the image with the given compose file, compose.yaml or
compose.bridge.yaml, in a project of its own, and removes it afterwards. It
needs Linux and Docker Engine: it adds a Docker network with a public address
range for a moment. It checks that:

- the container gets healthy by its own health check, doesn't run as root and
  serves the UI
- the LAN filter refuses a client whose address isn't private and serves one
  whose address is, both through the port as the compose file opens it, so Docker
  passes the client's own address on; and nothing answers on IPv6. It first
  shows with a listener of its own that it does come from that address, and
  reads in the node's log which address the node sees.
- a request without a key or with a wrong one is refused, from this machine too,
  `folo token show` gives a key that works, a `control` key can't make invites,
  a rotated key stops working, and `folo status` finds its key by itself
- somebody who guesses keys shuts out neither a key that worked before from the
  same address nor `folo status`
- the log says how to get the key and doesn't hold it
- the source node `--source` (a full `folo`) joins with an invite, takes a
  request through the controller, is named by a new zone, and links again after
  the container restarts, with its settings kept; and a zone made with the flash
  limiter on, as docs/guides/docker.md does it, has it on
- the container stops cleanly. No light is attached, so this says nothing about
  releasing one.

With `folo-source` on the PATH the request has to reach the source's effect
engine. Without it the source itself answers, and the test says that it checked
less; `--require-engine` makes that a failure.

`--node <folo>` in place of `--image` runs a controller-only `folo` directly
instead, to try this script without Docker. Everything is on loopback then, so
the LAN filter isn't checked, and the test says so.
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
from contextlib import suppress
from ipaddress import ip_address, ip_network
from pathlib import Path
from typing import Any, Protocol

START_TIMEOUT = 60.0  # a first start on a CI runner can be slow
STOP_TIMEOUT = 20  # seconds, as in the compose files
NAME = 'Smoke test source'
# TEST-NET-3 (RFC 5737): a public range that nobody has. Docker gives this
# computer its first address.
PUBLIC_NETWORK, PUBLIC_HOST = '203.0.113.0/24', '203.0.113.1'
# Without this Docker rewrites the source of what this computer sends to its own
# address there: it leaves through `lo`, not through that network's bridge. The
# node would then see a private address, whatever its filter does.
KEEP_SOURCE = 'com.docker.network.bridge.enable_ip_masquerade=false'
# The private ranges of docs/architecture/security.md. Python's `is_private` also
# counts TEST-NET-3.
PRIVATE = [ip_network(net) for net in ('10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16')]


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


def run(
    *command: str | Path, stdin: str | None = None, settings: dict[str, str] | None = None
) -> subprocess.CompletedProcess[str]:
    """Runs a command, and keeps its output: it may hold a key."""
    return subprocess.run(
        command,
        input=stdin,
        capture_output=True,
        encoding='utf-8',
        env=clean_environment() | (settings or {}),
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

    def start(self) -> None: ...
    def check_filter(self) -> bool: ...
    def folo(self, *arguments: str) -> str: ...
    def log(self) -> str: ...
    def restart(self) -> None: ...
    def stop(self) -> None: ...
    def remove(self) -> None: ...


class Container:
    """The image as a compose file runs it."""

    def __init__(self, image: str, file: Path) -> None:
        self.port = free_port()
        self.name = f'folo-smoke-{secrets.token_hex(4)}'
        self.bridge = 'network_mode: host' not in file.read_text(encoding='utf-8')
        self.command = ['docker', 'compose', '--project-name', self.name, '--file', str(file)]
        # What docker/.env gives. The invite holds FOLO_HOST; FOLO_BIND stays the file's own
        self.settings = {'FOLO_IMAGE': image, 'FOLO_PORT': str(self.port), 'FOLO_HOST': '127.0.0.1'}
        self.id = ''

    def compose(self, *arguments: str) -> str:
        done = run(*self.command, *arguments, settings=self.settings)
        check(done.returncode == 0, f'docker compose {arguments[0]}: {done.stderr.strip()}')
        return done.stdout.strip()

    def start(self) -> None:
        self.compose('up', '--detach', '--no-build', '--pull', 'never')
        self.id = self.compose('ps', '--quiet', 'folo')
        self.wait_until_healthy()
        self.check_image()

    def inspect(self, template: str) -> str:
        return output('docker', 'inspect', '--format', template, self.id)

    def wait_until_healthy(self) -> None:
        def healthy() -> bool:
            state = self.inspect('{{.State.Status}} {{.State.Health.Status}}')
            check(state.startswith('running'), f'the container is {state}')
            return state == 'running healthy'

        # The first check may come only after the interval of 30 s
        wait_for("the container doesn't get healthy", healthy, 90)

    def check_image(self) -> None:
        user = self.inspect('{{.Config.User}}')
        check(user.split(':')[0] not in ('', '0', 'root'), f'the image runs as {user!r}')
        with tempfile.TemporaryDirectory() as folder:
            marker = Path(folder) / 'install-type'
            output('docker', 'cp', f'{self.id}:/opt/folo/install-type', marker)
            check(marker.read_text(encoding='utf-8').strip() == 'docker', 'the install-type marker')
        with urllib.request.urlopen(f'http://127.0.0.1:{self.port}/', timeout=30) as page:
            check(b'assets/' in page.read(), 'the image was built without the UI')

    def refuses(self, address: str, way: str) -> None:
        """
        Every request from PUBLIC_HOST is refused, `/health` too: it needs no key, but
        the filter comes first. The node gives `client_not_allowed` to no loopback or private
        address while remote access is on, so that answer also says what it saw.
        """
        for path in ('/health', '/state', '/auth/requests'):
            status, answer = call(self.port, 'GET', path, address=address)
            if status == 403 and answer['error']['code'] == 'client_not_allowed':
                continue
            seen = seen_from(self, address)
            check(seen != PUBLIC_HOST, f'the LAN filter lets {seen} in: {status} for {path} {way}')
            check(False, f'{status} for {path} {way}: the node sees {seen} and not {PUBLIC_HOST}')

    def check_filter(self) -> bool:
        """A client with a public address gets nothing (ADR-0009 D1), and IPv6 is closed (D9)."""
        network = f'{self.name}-public'
        output(
            *('docker', 'network', 'create', '--subnet', PUBLIC_NETWORK),
            *('--opt', KEEP_SOURCE, network),
        )
        try:
            # Through the port as others reach it. What this computer sends to one of its own
            # addresses comes from that address, if nothing rewrites it
            source = source_towards(PUBLIC_HOST)
            check(source == PUBLIC_HOST, f'this test comes from {source}, not from {PUBLIC_HOST}')
            self.refuses(PUBLIC_HOST, 'through the opened port')
            gateway = '{{(index .IPAM.Config 0).Gateway}}'
            private = output('docker', 'network', 'inspect', '--format', gateway, 'bridge')
            seen = seen_from(self, private)
            lan = seen is not None and any(ip_address(seen) in net for net in PRIVATE)
            check(lan, f'the node sees {seen} and no private address for a client at {private}')
            answer = call(self.port, 'GET', '/state', address=private)
            expect(answer, 401, f'a client with the private address {seen}, without a key')
            if self.bridge:
                # And at the container's own address, with Docker's port handling left out
                output('docker', 'network', 'connect', network, self.id)
                inside = f'{{{{(index .NetworkSettings.Networks "{network}").IPAddress}}}}'
                self.refuses(self.inspect(inside), "at the container's address")
        finally:
            if self.bridge:
                run('docker', 'network', 'disconnect', '--force', network, self.id)
            run('docker', 'network', 'rm', network)

        try:
            socket.create_connection(('::1', self.port), timeout=5).close()
        except OSError:
            pass
        else:
            check(False, 'the port answers on IPv6, where the LAN filter may see no client address')
        ports = self.inspect('{{json .NetworkSettings.Ports}}')
        published: dict[str, list[dict[str, str]] | None] = json.loads(ports) or {}
        hosts = {at['HostIp'] for bound in published.values() for at in bound or []}
        check(hosts == ({'0.0.0.0'} if self.bridge else set()), f'the port is published on {hosts}')
        return True

    def folo(self, *arguments: str) -> str:
        return self.compose('exec', '--no-TTY', 'folo', 'folo', *arguments)

    def log(self) -> str:
        done = run('docker', 'logs', self.id)
        return done.stdout + done.stderr

    def restart(self) -> None:
        self.compose('restart', '--timeout', str(STOP_TIMEOUT))
        self.wait_until_healthy()

    def stop(self) -> None:
        self.compose('stop', '--timeout', str(STOP_TIMEOUT))
        status = self.inspect('{{.State.ExitCode}}')
        check(status == '0', f'the container stopped with {status}')

    def remove(self) -> None:
        run(*self.command, 'down', '--volumes', '--timeout', '0', settings=self.settings)


class Node:
    """A `folo` on this computer, on loopback, with a home of its own."""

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

    def check_filter(self) -> bool:
        seen = seen_from(self, '127.0.0.1')
        check(seen == '127.0.0.1', f'the node sees {seen} and not 127.0.0.1')
        return False  # only loopback reaches it

    def healthy(self) -> bool:
        runs = self.process is not None and self.process.poll() is None
        check(runs, f'the {self.role} node ended')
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
        process.send_signal(signal.CTRL_BREAK_EVENT if sys.platform == 'win32' else signal.SIGTERM)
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
    port: int,
    method: str,
    path: str,
    key: str | None = None,
    body: object = None,
    address: str = '127.0.0.1',
    timeout: float = 30,
) -> tuple[int, Any]:
    """A client API request; the status and the JSON answer."""
    request = urllib.request.Request(f'http://{address}:{port}/api/v1{path}', method=method)
    # The name every node takes, whatever address it is asked at: anybody can send it
    request.add_header('Host', f'127.0.0.1:{port}')
    if key is not None:
        request.add_header('Authorization', f'Bearer {key}')
    if body is not None:
        request.add_header('Content-Type', 'application/json')
        request.data = json.dumps(body).encode()
    try:
        with urllib.request.urlopen(request, timeout=timeout) as answer:
            status, text = answer.status, answer.read()
    except urllib.error.HTTPError as refused:
        status, text = refused.code, refused.read()
    return status, json.loads(text) if text else None


def source_towards(address: str) -> str:
    """The address that a listener on this computer sees for a connection to `address`."""
    with socket.create_server(('0.0.0.0', 0)) as listener:
        listener.settimeout(5)
        port = listener.getsockname()[1]
        with socket.create_connection((address, port), timeout=5):
            connection, peer = listener.accept()
            connection.close()
    return peer[0]


def seen_from(controller: Controller, address: str) -> str | None:
    """
    The address the node sees for a client that reaches it at `address`; `None` when it
    turns the client away. A request for a key needs none, and the node logs who asks. It
    then waits for an admin, so the client hangs up.
    """
    asked = f'smoke-{secrets.token_hex(4)}'
    body = {'name': 'Smoke test', 'request_id': asked}
    with suppress(TimeoutError, urllib.error.URLError):
        call(controller.port, 'POST', '/auth/requests', body=body, address=address, timeout=2)
    line = re.search(rf'a client at (\S+) asks for a key, as request {asked}', controller.log())
    return line[1] if line else None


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
    status = json.loads(controller.folo('status', '--json'))
    check(status['running'] is True, "`folo status` doesn't reach the node")

    # Somebody at the same address guesses (ADR-0055 D11)
    for guess in range(8):
        call(port, 'GET', '/state', f'folo_c_{guess:043}')
    expect(call(port, 'GET', '/state', f'folo_c_{"y" * 43}'), 429, 'one more guess')
    expect(call(port, 'GET', '/state', rotated), 200, 'with a known key beside the guesses')
    controller.folo('status')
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
    # A new zone waits for this source, not for one that the image can't have
    zone = expect(call(port, 'POST', '/zones', key, {'name': NAME}), 201, 'a new zone')
    named = [surface['sources'] for surface in zone['surfaces']]
    check(named == [[paired()[0]['id']]], f'the new zone names the sources {named}')
    # The body that docs/guides/docker.md gives for a zone with the limiter on
    limited = {'name': 'Desk', 'flash_limiter': {'enabled': True}}
    zone = expect(call(port, 'POST', '/zones', key, limited), 201, 'a zone with the limiter')
    check(zone['flash_limiter']['enabled'] is True, "the zone's flash limiter is off")
    settings = expect(call(port, 'GET', path, key), 200, "the source's settings")
    changed = {**settings, 'name': NAME}
    expect(call(port, 'PUT', path, key, changed), 200, "a change of the source's settings")

    controller.restart()
    wait_for("the source doesn't link again after a restart", reached, 90)
    check(paired()[0]['name'] == NAME, "the source's settings weren't kept")
    expect(call(port, 'GET', '/state', key), 200, 'with the admin key after a restart')


def main() -> None:
    parser = argparse.ArgumentParser(description='Smoke test of the controller image.')
    under_test = parser.add_mutually_exclusive_group(required=True)
    under_test.add_argument('--image', help='the image to test')
    under_test.add_argument('--node', type=Path, help='a controller-only folo, without Docker')
    parser.add_argument('--compose', type=Path, help='the compose file that runs the image')
    parser.add_argument('--source', type=Path, required=True, help='a full folo, for the source')
    parser.add_argument(
        '--require-engine', action='store_true', help='fail without folo-source on the PATH'
    )
    arguments = parser.parse_args()
    if (arguments.image is None) != (arguments.compose is None):
        parser.error('--image and --compose go together')
    has_engine = shutil.which('folo-source') is not None
    check(has_engine or not arguments.require_engine, 'no folo-source on the PATH')

    with tempfile.TemporaryDirectory(prefix='folo-smoke-') as folder:
        work = Path(folder)
        controller: Controller
        if arguments.image:
            controller = Container(arguments.image, arguments.compose.resolve())
        else:
            controller = Node(arguments.node.resolve(), work / 'controller', 'controller')
        source = Node(arguments.source.resolve(), work / 'source', 'source')
        try:
            controller.start()
            filtered = controller.check_filter()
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
    if not filtered:
        print('NOT CHECKED: the LAN filter (no container)')
    if not has_engine:
        print("NOT CHECKED: that requests reach the source's effect engine (no folo-source)")
    print('smoke test passed' + ('' if filtered and has_engine else ', as far as it was checked'))


if __name__ == '__main__':
    main()
