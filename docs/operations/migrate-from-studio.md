# Move from the studio

Status: Accepted

How to bring the settings of the FOLO studio (`studio.json`) into the node. Exactly what becomes what is in the [configuration model](../specs/config-model.md#migration-from-the-current-studiojson-version-1).

`folo` is the node. From a checkout, write `uv run cargo run -p folo-node --` in its place.

## Before you start

- **Close the studio.** Both would drive the same strip at the same priority.
- **The lights may come on at once.** If the studio had Hyperion on, the node drives the strip as soon as it runs. To look around first, import a copy of the file in which `hyperion.enabled` is `false`.
- **The import never changes `studio.json`.** It leaves a copy beside it, `studio.json.v1.bak`. The node only reads the file once, so later changes in the studio don't follow.
- The node calls the effect engine, `folo-source`, for this. It must be beside the node or on the `PATH`.

## Import

**By itself:** a node that has no zones yet takes the first `studio.json` it finds: in its home folder, then in the folder you start it from.

**On purpose,** with the node stopped:

```
folo config import <path to studio.json> --home <folder>
```

| Exit status | Meaning |
|---|---|
| 0 | Imported |
| 1 | It failed. The message says why |
| 3 | A node runs on this home folder. Stop it first |

**Importing again replaces your zones, scenes, devices and sources** with what the file says. Changes made in the node since are lost, and paired sources need a new invite. Make a [backup](backup-and-restore.md) first.

If a first run can't import the file, the node starts empty and its log says why. Fix the cause and import on purpose.

## What you get

| In the studio | In FOLO |
|---|---|
| The strip and its segments | The zone "Default", with a scene named "From the studio" |
| Saved presets | Scenes in **My presets**, without their descriptions |
| Hyperion's address, port, priority and rate | The device `hyperion` |
| Audio input, gain, auto level | **Sources**, "This computer" |
| Ambient light, beat timing, album colours | The zone's settings |
| The default preset | The default scene |

The flash limiter is off, as for any zone.

## Check

1. Start the node, and open its page.
2. **Home** should list "Default" with "From the studio", and "Output on".
3. Play music, and compare with what you know.
4. If the strip stays dark, see [troubleshooting](../guides/troubleshooting.md#a-dark-strip-and-everything-else-works).

## Go back

Stop the node and start the studio. Its file is as you left it.

To start over in the node, stop it and delete its home and data folders (`folo status` shows both). This also deletes its keys and pairings.
