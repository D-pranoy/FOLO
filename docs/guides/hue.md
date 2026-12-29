# Set up Philips Hue

Status: Accepted

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

**The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**. FOLO drives no light until someone has answered this warning.

On the computer that runs FOLO, its page is `http://127.0.0.1:8778/`, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777.

You need a square Hue Bridge (v2) or a Hue Bridge Pro, with current software, and lights that can show colour. Older round bridges can't stream.

FOLO's Hue support was tested with a simulated bridge. Read the [safety rules](../process/testing-policy.md#live-device-safety-rules) before the first try.

## Before you start

- Stop Hue Sync and other apps that stream to the bridge. A bridge takes one stream at a time.
- In the Hue app, make an **entertainment area** with the lights you want, and place them there. FOLO reads the lights and their places from it.

## 1. Add the bridge

1. In **Devices**, press **Search the network**, then **Pair** beside the bridge. **Pair a Hue bridge** opens the same steps.
2. If the search doesn't find it, type its address and press **Ask this address**. FOLO shows the name and id of what answers there. Press **Yes, use this bridge** only if it is your bridge.

## 2. Pair it

1. Press **Start**. You have 30 seconds.
2. Press the round button on the bridge.
3. Press **Finish** when the page says "Your bridge is paired".

If the button wasn't pressed in time, press **Try again**. If you left these steps, **Pair** on the bridge's card in **Devices** opens them again.

**"Trust its certificate?"** Some older bridges, and bridge software such as diyHue, have a certificate that Signify didn't sign. Only go on if you are sure that this is your bridge. The page says what to compare. Then type the last four characters of the fingerprint, and press **Pair with this certificate**.

**If FOLO says that the certificate changed, stop, and find out why first.** Another device could pretend to be your bridge. **Don't pair** keeps the bridge as it was.

## 3. Make a zone

1. In **Zones**, press **Set up a new zone**, and pick a type and a name.
2. Press **Show areas**, then **Lights of …** for your entertainment area.
3. Tick the lights, press **Save and place**, and check the places on the map. They come from the Hue app.
4. Turn the zone on.

A lamp is one light. A gradient strip is a line with a few parts. A zone of lamps only doesn't show on Home and Scenes yet: [pick its scene in the setup](zones-and-scenes.md#pick-a-scene).

## What FOLO does on the bridge

- It makes one entertainment area named **FOLO** and streams to that. It changes the lights in it when you turn zones on and off. Your own areas aren't touched.
- If you delete or rename the area **FOLO**, FOLO makes a new one.
- When the last Hue zone goes off, or FOLO stops, the lights go back to what they showed before.
- One stream holds at most 20 channels. A lamp takes one, a gradient light several. A light that doesn't fit is refused, and the others run.

## Keep a zone and a Hue area in step

A zone can follow a Hue area: changes to its name, type or light positions on one side are made on the other. It is off by default.

It can change a Hue area that you made, or your zone. So first note or photograph the area's lights and their places in the Hue app, [make a backup](../operations/backup-and-restore.md#make-a-backup) of FOLO, and [check it](../operations/backup-and-restore.md#check-a-backup).

1. In **Zones → Edit**, under **Hue sync**, pick **Import from Hue** (Hue wins), **Export to Hue** (FOLO wins) or **Two-way**.
2. Pick the **Hue area**. With **Export to Hue** you can also choose **Make a new area**.
3. Press **Show what changes**. If both sides differ, FOLO first asks for each thing which one to keep. Then it lists what it would change in the zone and on the bridge.
4. Check the list, and press **Turn sync on**. Nothing is written before that.

When both sides change the same thing later, FOLO writes nothing. The zone's **Hue sync** then says so: press **Choose what to keep**. **Off** ends the link, and leaves the area on the bridge as it is. [Hue](../integrations/hue.md#zone-sync) has the details.

## If another app has the bridge

The bridge shows "in use by another app". FOLO never takes the stream by itself. Stop the other app, and FOLO starts by itself soon after. To take the stream over instead, press **Who uses it** on the bridge's card in **Devices**, then **Take over…**, and confirm. The other app's stream stops.

## Remove the bridge

**Devices → Remove** forgets the pairing, which is in no backup. Adding the bridge again needs its button. In the Hue app you can then delete the area **FOLO**.
