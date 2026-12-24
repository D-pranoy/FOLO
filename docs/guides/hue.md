# Set up Philips Hue

Status: Accepted

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

**The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**.

The commands and addresses here use port **8778**, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then. On Linux, write `curl` in place of `curl.exe`.

You need a square Hue Bridge (v2) or a Hue Bridge Pro, with current software, and lights that can show colour. Older round bridges can't stream.

FOLO's Hue support was tested with a simulated bridge. Read the [safety rules](../process/testing-policy.md#live-device-safety-rules) before the first try.

## Before you start

- Stop Hue Sync and other apps that stream to the bridge. A bridge takes one stream at a time.
- In the Hue app, make an **entertainment area** with the lights you want, and place them there. FOLO reads the lights and their places from it.

## 1. Add the bridge

1. In **Devices**, press **Search the network**, then **Add** beside the bridge.
2. Don't use **Add by address** for a bridge. It leaves out the bridge's id, and FOLO can't pair without it.

The bridge now shows "not paired with the bridge: press its link button".

## 2. Pair it

**Not built yet:** the UI has no Pair button. [Send the request](api-requests.md) instead.

1. In the answer to this, find the entry whose `kind` is `hue`, and note its own `id` (not the `bridge_id` in its `settings`):

   ```
   curl.exe "http://127.0.0.1:8778/api/v1/providers"
   ```

2. Start pairing. You have 30 seconds to press the round button on the bridge:

   ```
   curl.exe -X POST -H "Content-Type: application/json" "http://127.0.0.1:8778/api/v1/providers/<id>/hue/pair"
   ```

3. Send the same request again, once a second or so, until `state` isn't `waiting` any more:

| `state` | Meaning |
|---|---|
| `waiting` | Press the button now |
| `paired` | Done. The bridge shows as connected |
| `timeout` | The button wasn't pressed in time. Start again |
| `failed` | `message` says why |

**"The bridge's certificate isn't signed by Signify":** some older bridges, and bridge software such as diyHue, have a certificate of their own. Only go on if you are sure that this is your bridge. Put the fingerprint from the message in a file, `confirm.json`:

```json
{"certificate_sha256": "<fingerprint>"}
```

Then pair again with it:

```
curl.exe --json "@confirm.json" "http://127.0.0.1:8778/api/v1/providers/<id>/hue/pair"
```

## 3. Make a zone

1. In **Zones**, press **Set up a new zone**, and pick a type and a name.
2. Press **Show areas**, then **Lights of …** for your entertainment area.
3. Tick the lights, press **Save and place**, and check the places on the map. They come from the Hue app.
4. Turn the zone on and [give it to a source](zones-and-scenes.md#give-the-zone-to-a-source).

A lamp is one light. A gradient strip is a line with a few parts. A zone of lamps only doesn't show on Home and Scenes yet: [apply its scene through the API](zones-and-scenes.md#pick-a-scene).

## What FOLO does on the bridge

- It makes one entertainment area named **FOLO** and streams to that. It changes the lights in it when you turn zones on and off. Your own areas aren't touched.
- If you delete or rename the area **FOLO**, FOLO makes a new one.
- When the last Hue zone goes off, or FOLO stops, the lights go back to what they showed before.
- One stream holds at most 20 channels. A lamp takes one, a gradient light several. A light that doesn't fit is refused, and the others run.

## Keep a zone and a Hue area in step

A zone can follow a Hue area: changes to its name, type or light positions on one side are made on the other. It is off by default.

It can change a Hue area that you made, or your zone. So first note or photograph the area's lights and their places in the Hue app, [make a backup](../operations/backup-and-restore.md#make-a-backup) of FOLO, and [check it](../operations/backup-and-restore.md#check-a-backup).

**Not built yet:** the UI has no control for it. In the zone's document, set `hue_sync`:

```json
"hue_sync": {"mode": "two_way", "configuration_id": "<id of the Hue area>"}
```

- `mode` is `off`, `import` (Hue wins), `export` (FOLO wins) or `two_way`.
- The ids of the areas are in the answer to `GET /providers/<id>/admin/entertainment`.
- When both sides changed the same thing, nothing is written, and FOLO's log says so. [Hue](../integrations/hue.md#zone-sync) has the details.

## If another app has the bridge

The bridge shows "in use by another app". FOLO never takes the stream by itself. Stop the other app, and FOLO starts by itself soon after. To take the stream over instead:

```
curl.exe -X POST -H "Content-Type: application/json" "http://127.0.0.1:8778/api/v1/providers/<id>/admin/entertainment_take_over"
```

## Remove the bridge

**Devices → Remove** forgets the pairing, which is in no backup. Adding the bridge again needs its button. In the Hue app you can then delete the area **FOLO**.
