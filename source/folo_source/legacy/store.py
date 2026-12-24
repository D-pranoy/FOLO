"""
The studio's configuration store (studio.py): the config in memory, saved to
studio.json shortly after changes, and scaled when the led count changes.
What a config is and how it is made valid is folo_source.migration.v1.
"""

import json
import logging
import os
import threading
from typing import Any

from folo_source.migration.v1 import default_config, new_id, sanitize_config

log = logging.getLogger(__name__)

SAVE_DELAY = 0.5


def scale_segments(cfg: dict[str, Any], led_count: int) -> dict[str, Any]:
    """
    Stretches the segments of a sanitized config to a new led count, so they
    keep their share of the strip.
    """
    old_count = cfg['led_count']
    if old_count == led_count:
        return cfg
    ratio = led_count / float(old_count)
    segments = []
    for seg in cfg['segments']:
        start = round(seg['start'] * ratio)
        end = max(start, round((seg['end'] + 1) * ratio) - 1)
        segments.append(dict(seg, start=start, end=end))
    return dict(cfg, segments=segments)


class ConfigStore:
    """
    Holds the current config and saves it to disk shortly after changes.
    The config dict is replaced as a whole on every change, so readers can
    use a reference to it without locking.
    """

    def __init__(self, path):
        self.path = path
        self.config: dict[str, Any] = {}  # load() fills it
        # Pages compare these to notice changes made elsewhere
        self.server_id = new_id()
        self.revision = 0
        self._lock = threading.Lock()
        self._timer = None

    def versioned(self):
        """
        The config as sent to the web UI, tagged with its revision.
        """
        return dict(self.config, revision=self.revision, server_id=self.server_id)

    def load(self, lookup_led_count):
        """
        Loads the config file (or creates the default). lookup_led_count is
        called with the hyperion settings and returns the led count of the
        running hyperion, or None if it can't be reached.
        """
        data = None
        if os.path.exists(self.path):
            try:
                with open(self.path, encoding='utf-8') as config_file:
                    data = json.load(config_file)
            except (OSError, ValueError) as exc:
                log.warning('could not read %s: %s', self.path, exc)
        stored = sanitize_config(data)
        led_count = lookup_led_count(stored['hyperion']) or stored['led_count']
        if data is None:
            self.config = default_config(led_count)
        else:
            self.config = sanitize_config(scale_segments(stored, led_count), led_count)
        self.save()
        return self.config

    def update(self, data):
        """
        Replaces the config. A client that hasn't seen a led count change yet
        sends its own count, and its segments are scaled to the current one.
        """
        led_count = self.config['led_count']
        posted_count = data.get('led_count') if isinstance(data, dict) else None
        cfg = sanitize_config(data, posted_count or led_count)
        self.config = sanitize_config(scale_segments(cfg, led_count), led_count)
        self._changed()
        return self.config

    def reset(self):
        """
        Back to the default segments, keeping the audio and hyperion settings,
        the audio reactive mode, the ambient light, the beat and now playing
        settings and the saved presets.
        """
        fresh = default_config(self.config['led_count'])
        for key in (
            'audio',
            'hyperion',
            'reactive',
            'ambient',
            'beat',
            'now_playing',
            'presets',
            'default_preset',
        ):
            fresh[key] = self.config[key]
        return self.update(fresh)

    def set_led_count(self, led_count):
        self.config = sanitize_config(scale_segments(self.config, led_count), led_count)
        self._changed()
        return self.config

    def _changed(self):
        self.revision += 1
        with self._lock:
            if self._timer is not None:
                self._timer.cancel()
            self._timer = threading.Timer(SAVE_DELAY, self.save)
            self._timer.daemon = True
            self._timer.start()

    def save(self):
        with self._lock:
            if self._timer is not None:
                self._timer.cancel()
                self._timer = None
            tmp_path = self.path + '.tmp'
            with open(tmp_path, 'w', encoding='utf-8') as config_file:
                json.dump(self.config, config_file, indent=2)
            os.replace(tmp_path, self.path)
