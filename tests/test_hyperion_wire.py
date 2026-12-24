"""
The Hyperion golden (RB-10): tests/golden/hyperion/legacy.json holds the bytes the legacy sender
writes and how the studio scales segments to a new LED count, and the Rust provider's tests
compare against it. The commands must be what the studio's documentation says, and what the legacy
code does while it exists.
"""

from __future__ import annotations

import itertools
import json

import pytest

from folo_source.legacy import json_client
from folo_source.legacy.hyperion import HYPERION_DURATION
from folo_source.legacy.store import scale_segments
from tests import hyperion_wire_cases as cases


def test_the_golden_is_what_the_cases_give() -> None:
    assert cases.WIRE.read_text(encoding='utf-8') == cases.dumps(cases.generate())


class RecordingSocket:
    """What JsonClient writes to, keeping the bytes."""

    def __init__(self) -> None:
        self.sent: list[bytes] = []

    def sendall(self, data: bytes) -> None:
        self.sent.append(data)

    def close(self) -> None:
        pass


def test_the_legacy_client_writes_the_golden(monkeypatch: pytest.MonkeyPatch) -> None:
    for entry in json.loads(cases.WIRE.read_text(encoding='utf-8'))['cases']:
        monkeypatch.setattr(json_client, 'ORIGIN', entry['origin'])
        client = json_client.JsonClient(
            '127.0.0.1', 19444, priority=entry['priority'], duration=HYPERION_DURATION
        )
        sock = RecordingSocket()
        client.socket = sock  # type: ignore[assignment]
        client.connected = True
        client.send_led_data(bytearray(entry['levels']))  # pyright: ignore[reportUnknownMemberType]
        client.disconnect()
        assert [data.decode('ascii') for data in sock.sent] == [entry['color'], entry['clear']]


def test_the_studio_scales_as_the_golden_does() -> None:
    for start, end, old, new, first, last in json.loads(cases.WIRE.read_text(encoding='utf-8'))[
        'scaling'
    ]:
        config = {'led_count': old, 'segments': [{'start': start, 'end': end}]}
        segment = scale_segments(config, new)['segments'][0]
        assert (segment['start'], segment['end']) == (first, last)


def test_the_commands_are_the_documented_ones() -> None:
    for entry in json.loads(cases.WIRE.read_text(encoding='utf-8'))['cases']:
        color = json.loads(entry['color'])
        assert color['command'] == 'color'
        assert color['color'] == entry['levels']
        assert color['priority'] == entry['priority']
        assert color['origin'] == entry['origin']
        assert color['duration'] == 2000
        assert entry['color'].endswith('\n')
        assert json.loads(entry['clear']) == {'command': 'clear', 'priority': entry['priority']}


def test_the_parity_golden_is_the_legacy_bytes_of_the_renderer_goldens() -> None:
    assert cases.PARITY.read_text(encoding='utf-8') == cases.dumps_parity(cases.generate_parity())


def test_the_parity_frames_change_from_one_to_the_next() -> None:
    for entry in json.loads(cases.PARITY.read_text(encoding='utf-8'))['cases']:
        lines = entry['lines']
        assert len(lines) >= cases.PARITY_FRAMES // 2, entry['png']
        assert all(a != b for a, b in itertools.pairwise(lines)), entry['png']
        assert all('"origin": "Audio Effects"' in line for line in lines)
