# Move from the studio

Status: Accepted

How to bring the settings of the FOLO studio (`studio.json`) into the node. Exactly what becomes what is in the [configuration model](../specs/config-model.md#migration-from-the-current-studiojson-version-1).

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

FOLO drives no light until someone has answered this warning.

**The imported zone has the flash limiter off,** unless you chose the limiter for all zones when you answered the warning, or the zone it replaces has it on. On a node where the warning was answered before, its lights may come on as soon as the node runs. A new node keeps them off until someone has answered. If anyone in your household needs the limiter, use [the safe order](#the-safe-order-with-the-lights-off-first).

`folo` is the node. From a checkout, write `uv run cargo run -p folo-node --` in its place, and use the same `--home` and `--port` for every command.

## Before you start

1. **Close the studio.** Both would drive the same strip at the same priority.
2. **Copy `studio.json` to a safe place,** and open the copy to check that it is readable. The import never changes your file, and nothing here deletes it. This copy is for your peace of mind.
3. **If the node has settings already,** [make a backup](backup-and-restore.md#make-a-backup) and [check it](backup-and-restore.md#check-a-backup). An import replaces:
   - zones. The flash limiter stays on where the zone it replaces has it on, and is on in every zone if you chose it for all zones. Otherwise it is **off** afterwards
   - scenes, devices and sources; paired sources need a new invite
   - **the presets you saved in FOLO.** Only those from the studio are there afterwards

The node calls the effect engine, `folo-source`, for this. It must be beside the node or on the `PATH`.

## Import

**By itself:** a node that has no zones yet takes the first `studio.json` it finds: in its home folder, then in the folder you start it from. If the studio had Hyperion on, the node drives the strip as soon as someone has answered the photosensitivity warning.

**On purpose,** with the node stopped:

```
folo config import <path to studio.json> --home <folder>
```

| Exit status | Meaning |
|---|---|
| 0 | Imported |
| 1 | It failed. The message says why |
| 3 | A node runs on this home folder. Stop it first |

The import leaves a copy beside your file, `studio.json.v1.bak`. The node reads the file only once, so later changes in the studio don't follow.

If a first run can't import the file, the node starts empty and its log says why. Fix the cause and import on purpose.

### The safe order, with the lights off first

**On a new node** the lights stay off until someone has answered the warning:

1. Import on purpose, into a new home folder, and start the node. No light comes on.
2. Open FOLO's page. The setup opens by itself. Press **Start** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**. The limiter is on before the first light comes on.

Without a browser, `folo flash-warning --limiter on` does the same as step 2.

**On a node where the warning was answered before,** or to look at everything first:

1. Make a second copy of `studio.json`. In this copy, set `hyperion.enabled` to `false`.
2. Import that copy on purpose, and start the node. No light comes on.
3. Open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**.
4. In **Devices**, switch on **Use it** for Hyperion. The lights start now.

## What you get

| In the studio | In FOLO |
|---|---|
| The strip and its segments | The zone "Default", with a scene named "From the studio" |
| Saved presets | Scenes in **My presets**, without their descriptions |
| Hyperion's address, port, priority and rate | The device `hyperion` |
| Audio input, gain, auto level | **Sources**, "This computer" |
| Ambient light, beat timing, album colours | The zone's settings |
| The default preset | The default scene |
| (nothing) | The flash limiter: **off**, unless you chose it for all zones or the zone it replaces has it on |

## Check

1. Start the node, and open its page.
2. **Home** should list "Default" with "From the studio", and "Output on".
3. **Turn the flash limiter on** if anyone needs it. An import turns it on only if you chose it for all zones, or if the zone it replaces has it on. Open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**.
4. Play music, and compare with what you know.
5. If the strip stays dark, see [troubleshooting](../guides/troubleshooting.md#a-dark-strip-and-everything-else-works).

## Go back

Stop the node and start the studio. Its file is as you left it.

## Start over in the node

This puts zones, scenes, presets, keys, pairings and the settings in `node.toml` out of use, so keep the old folders.

1. [Make a backup](backup-and-restore.md#make-a-backup) and [check it](backup-and-restore.md#check-a-backup).
2. Note the folders that `folo status` shows as `home` and `data`. Then stop the node.
3. **If `studio.json` or `studio.json.v1.bak` is in one of them, move both files out,** to a folder of your own. They are your originals. Never delete them.
4. **Rename** the home folder, for example to `folo-old`, and the data folder if it is another one. Don't delete them.
5. Start the node from a folder that has no `studio.json` in it, or import again on purpose. It makes new folders. Started beside a `studio.json`, it imports that at once, with the flash limiter off. Its lights stay off until someone has answered the photosensitivity warning again.
6. If you use sources or other devices, [turn on remote access](../guides/remote-access.md#turn-on-remote-access), restart it, and allow its port in the firewall. Then make new client keys.
7. On each source, run [`folo pair reset`](recover-a-source.md#reset-the-pairing), and join again: the node has a new identity now.

Once everything works, you can delete the renamed folders. Look into them once more first: no `studio.json` of yours may be in there.
