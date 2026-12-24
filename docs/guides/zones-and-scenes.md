# Zones, scenes and presets

Status: Accepted

| Word | Meaning |
|---|---|
| **Device** | What FOLO sends light to: a Hyperion, a WLED or a Hue bridge |
| **Zone** | A set of lights and where they are in the room |
| **Scene** | How a zone looks: its segments, colours and what they react to |
| **Preset** | A scene you saved yourself |
| **Source** | A computer that listens to sound and draws the scenes. The controller is one itself: "This computer" |

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

Many scenes flash quickly. **The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**. A zone with a strip also has the switch **Limit flashes in all zones** in the card **Settings** at the bottom of **Home**; open the card first. A zone you make later starts without the limiter, unless you turned it on in the setup of the same browser.

When you open FOLO's page for the first time, a short setup shows this warning, and says where to find things.

The commands and addresses here use port **8778**, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then. On Linux, write `curl` in place of `curl.exe`.

## Make a zone

1. Add your devices in **Devices** first: [WLED and Hyperion](wled-and-hyperion.md), [Hue](hue.md).
2. In **Zones**, press **Set up a new zone**.
3. Pick a type and give it a name. **TV or screen** adds a surface for [screen sync](screen-sync.md). The others only change how the room map starts.
4. Press **Show lights** (or **Show areas** for Hue) and tick the lights you want. For Hyperion you type the number of LEDs.
5. Press **Save and place**. The zone exists now, and is off.
6. Drag the lights to where they are. For each light you can also set the height, reverse the direction or turn it a quarter. For a matrix you say where the first LED is and how it is wired.
7. **Test on the lights…** lights the real lights, after you confirm. **Anyone sensitive to flashing light should look away or leave the room first:**
   - **Identify** pulses a light.
   - **Sweep** moves one lit LED along it. If it runs the wrong way, press **Reverse direction**.
   - **Show positions on the lights** colours each LED by its place: red grows to the right, green to the front, blue upwards.
8. Press **Turn the zone on**.
9. **Give the zone to a source,** as below. Without this step the zone shows only its background and its ambient light.

**One light, one zone.** Only one zone at a time can drive a light. If another zone that is on has it, FOLO asks. **Take over** turns that other zone off completely.

A light can't be added to a zone in the UI later: make a new zone, or change `targets`, `surfaces` and `mappings` [through the API](api-requests.md).

### Give the zone to a source

First [make a backup](../operations/backup-and-restore.md#make-a-backup) and [check it](../operations/backup-and-restore.md#check-a-backup): these steps overwrite settings.

**Not built yet:** FOLO doesn't assign a new zone to a source by itself, and the UI has no control for it. A zone that came from [`studio.json`](run-from-source.md#move-from-studiojson) is assigned already.

1. Read the zones, and note the `id` of each entry in your zone's `surfaces`:

   ```
   curl.exe "http://127.0.0.1:8778/api/v1/zones"
   ```

2. Save the settings of the source "This computer":

   ```
   curl.exe -o local.json "http://127.0.0.1:8778/api/v1/sources/local"
   ```

3. In `local.json`, add those ids to the list `surfaces`. Keep the ones that are there:

   ```json
   "surfaces": ["main", "1a2b3c4d", "5e6f7a8b"]
   ```

4. Send it back:

   ```
   curl.exe -X PUT --json "@local.json" "http://127.0.0.1:8778/api/v1/sources/local"
   ```

For a zone another computer should draw, see [Add a second computer](second-computer.md#let-it-drive-a-zone).

## Pick a scene

**Scenes → Gallery** lists the scenes in groups, with a search. Click one to use it on the zone. **Undo** brings back what was there. ▾ shows what the scene listens to. A scene that flashes quickly has a **Flashing** badge.

Good to know:
- Home and Scenes list only zones that have a strip. For a zone of single lamps, [send the request](../specs/client-api.md#applying-scenes-and-reset-all) `POST /scenes/{ref}/apply` instead.
- A built-in scene is made for one strip. In a zone with several strips, or with a strip and single lamps, it goes to one strip, and the other lights stay dark. Make a zone for each strip, and one for the lamps, for now.
- A scene is copied into the zone. Changing it never changes the gallery.

**Reset all** (Scenes → Edit → Segments) puts the zone back to the default scene, full brightness and a black background. ★ in a scene's details makes that scene the default.

## Change a scene

**Scenes → Edit** opens the editor of the zone's scene:
- **Spectrum:** drag a box to change the frequencies a segment listens to, and its lines to change when it lights up.
- **LEDs:** drag segments along the strip, or up and down to another row. Where segments overlap, the brightest wins.
- **Selected segment:** the trigger, mode, direction, colours and speed.

Triggers:

| Trigger | Lights when |
|---|---|
| **Level** | the sound in its range is louder than the threshold |
| **Hits** | the sound suddenly jumps above its own average |
| **Beat** | the music has a beat. It needs a few seconds of steady music first |

Delete removes the selected segment, and Ctrl+D copies it.

## Save a preset

In **Scenes → Gallery**, press **Save current**, and give it a name and tags. It appears in **My presets**. To rename or delete one, open ▾ and press **Edit**. You can keep 60.

A preset fits other strips too: it is scaled to the zone's length. Presets are part of a [backup](../operations/backup-and-restore.md).

## Music and ambient light

On **Home**, for the zone you pick:
- **Audio reactive:**
  - **On** follows the sound.
  - **Auto** follows the sound, and fades to the ambient light when it has been quiet for a while.
  - **Off** shows the ambient light only.
- **Brightness** dims the whole zone. The keys `[` and `]` do the same.
- **Output** turns the zone off and on.
- **Music** shows what is playing. **Album colors** gives the scene the colours of the album art. **Beat timing** fires the beats earlier or later when the lights don't match the sound.

The colour, style and brightness of the ambient light are in **Zones → Edit**, under **Ambient light**. So is the background colour.

What FOLO listens to is in **Sources**, on the card of the computer: everything you hear, one output, an input, only one app, or everything except one app. On Linux it can't pick a single app.
