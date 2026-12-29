# Screen sync

Status: Accepted

Screen sync colours the lights around a TV or monitor like the picture on it.

**Early:** the parts work together in tests with a made-up screen. They haven't been checked on real screens and lights yet.

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

Films and games can flash too. The flash limiter covers screen sync. **The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**. FOLO drives no light until someone has answered this warning.

The commands and addresses here use port **8778**, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then. On Linux, write `curl` in place of `curl.exe`.

## What you need

| System | |
|---|---|
| **Windows** | Works with what the [build](run-from-source.md#build) makes |
| **Linux with Wayland** | `folo-capture` built with its `portal` feature: `cargo build -p folo-capture --features portal`. This needs the development files of PipeWire 1.0 or newer, and at run time a desktop portal that can share screens (KDE Plasma and GNOME have one) |
| **Linux with X11** | Not supported |
| **[Docker](docker.md)** | No screen sync in the container. A computer that joins it as a source can capture its own screen |
| **A node started with `--service`** | No screen sync: it runs outside your desktop session |

One screen per computer. FOLO captures only while a zone that is on shows it.

## Set it up

First [make a backup](../operations/backup-and-restore.md#make-a-backup) and [check it](../operations/backup-and-restore.md#check-a-backup): these steps overwrite settings.

1. **Make the zone.** In **Zones**, make a zone of the type **TV or screen** with the lights around your screen ([how](zones-and-scenes.md#make-a-zone)). Place them on the map around the TV. The TV is 1.2 m wide and stands at the front of the room.
2. **Run the wizard.** In **Sources**, on the card of your computer, press **Set up screen sync** under **Screens**. It asks one thing at a time:
   - which computer, if there are several
   - which screen. On Linux there is one entry, `portal`: your desktop asks which screen later
   - which zone shows it. Press **Show the screen here**. The zone gets a copy of its scene that shows the screen, and is turned on. The scene it had is kept
   - permission to capture, if your system asks for it
   - the black bars of films

   If something doesn't go as you want, **Undo** takes back what the wizard changed, except the black bars.
3. **Find the ids.** Save the zone with `curl.exe -o zone.json "http://127.0.0.1:8778/api/v1/zones/<zone id>"`. In its `surfaces`, note the `id` of the one with the role `canvas.screen`: the **screen surface**.
4. **Point strips at the screen.** Single lamps and matrices of a TV zone follow the screen surface already. A strip doesn't. In `zone.json`, under `mappings`, find the entry whose `target` is the strip, and change these fields:

   ```json
   "surface": "<id of the screen surface>",
   "method": "plane",
   "ranges": []
   ```

   Send it back with `curl.exe -X PUT --json "@zone.json" "http://127.0.0.1:8778/api/v1/zones/<zone id>"`. [Send a request to the API](api-requests.md) explains these commands.

Don't pick a scene from the gallery for this zone: it takes the place of the screen scene. If you did, run the wizard again.

## Settings

On the source's card, beside the screen:
- **Profile:** **Video** for films. **Game** reacts faster to changed black bars, and ignores the outer edge of the picture.
- **Black bars:** **Detect** finds the bars of wide films and leaves them out. If it gets them wrong, choose **21:9**, **4:3** or **Off**.

In the layer's `params`: `smoothing` (milliseconds, 150 by default; lower is quicker), `saturation`, `brightness`, and `mode`: `area` for the whole picture or `edge` for its border. The [configuration model](../specs/config-model.md#entities-summary) lists them all.

## Consent on Linux

The first time, your desktop asks which screen to share. FOLO remembers the answer. It asks again when the set of screens changes, for example when a TV was off. FOLO then also shows a notification.

If you decline, or stop the share in your desktop, FOLO doesn't ask again by itself. Press **Try again** in the wizard, or switch the screen off and on in **Sources**.

## Protected content

Some films and streaming apps don't let any program see their picture. The lights then keep the last colours they had. FOLO can't get around this. The zone shows a banner while this lasts.

The banner also says when Windows' privacy setting doesn't allow the capture. On the computer itself it has a link to that setting.

## Privacy

- The picture never leaves the computer, and is never saved.
- The zone's surface is a very small copy of it, 64 × 36 dots. The controller gets that, and devices that have a key can see it.

More is in [display capture](../integrations/display-capture.md).
