# Set up WLED and Hyperion

Status: Accepted

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

**The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**. FOLO drives no light until someone has answered this warning.

FOLO's WLED and Hyperion support was tested with simulated devices. Read the [safety rules](../process/testing-policy.md#live-device-safety-rules) before the first try.

## WLED

1. In **Devices**, press **Search the network**, then **Add** beside your WLED. If it isn't found, use **Add by address** with its IP address or name. **Add WLED, step by step** leads through the same.
2. Open **Settings on the device**. FOLO reads the device and lists what may cause trouble.
3. Save WLED's configuration in WLED's own page, and check that the saved file opens. FOLO can't undo a change on the device.
4. Look at **Realtime settings**. If there is a **Fix** button, it says what it would change:
   - receiving light data over the network is on
   - the lights are free again 2 seconds after FOLO stops
   - WLED doesn't dim or colour-correct FOLO's light a second time
5. [Make a zone](zones-and-scenes.md#make-a-zone). **Show lights** offers the whole strip, each segment, and the matrix if the device has one.

Good to know:
- **Pick the strip or its segments,** not both: they are the same LEDs.
- **Brightness** in **Settings on the device** is WLED's own. With "Force max brightness" off, it dims FOLO too.
- **White LEDs:** FOLO can drive them only when WLED's auto-white mode is Manual or Dual. In the other modes WLED makes the white itself.
- **"Use main segment only":** if this is on in WLED, FOLO can only drive the main segment.
- **When FOLO stops,** or its zone goes off, WLED shows its own effect again.
- **Settings PIN:** a WLED with a PIN takes FOLO's light, but refuses **Rename** and **Fix**. **Not built yet:** there is no field for the PIN. You can [write it into `secrets.json`](#a-token-or-pin-by-hand) as `pin`.

In the same place you can switch the device on or off, rename it, restart it, and add, change or delete segments. FOLO says what will change, and asks first. Before you change or delete segments, save WLED's configuration again, as in step 3. Effects, presets and firmware stay in WLED's own page.

## Hyperion

1. In **Devices**, use **Add by address**: pick **Hyperion**, and type its address. Add the port if it isn't 19444, as in `192.0.2.10:19444`. Searching doesn't find Hyperion.
2. [Make a zone](zones-and-scenes.md#make-a-zone). **Show lights** lists Hyperion's running instances. Type the number of LEDs of the one you want, and press **Add**.

Good to know:
- **Changed LED count:** when you change the number of LEDs in Hyperion, FOLO follows within seconds. The scenes keep their proportions.
- **Priority:** FOLO sends at priority 100. In Hyperion, a source with a lower number hides it. **Settings on the device** lists the priorities, and **Clear** removes one.
- **"Automatic source":** if someone pinned another source in Hyperion, FOLO stays hidden. Press **Automatic source**.
- **Hyperion's own audio effect** can hide FOLO. Switch the component **AUDIO** off.
- **When FOLO stops,** it clears its priority. If it is killed, Hyperion frees the LEDs after 2 seconds.

### If Hyperion asks for a token

Hyperion needs an API token when FOLO runs on another computer, or when its local authentication is on. **Leave Hyperion's authentication as it is.**

**Not built yet:** FOLO's page can't take the first token, because it can only ask a Hyperion that already lets it in. Make a token in Hyperion's own page, and write it into FOLO's `secrets.json` as `token`, as below.

Later, while the old token still works, you can enter a new one in **Settings on the device**. Some versions of Hyperion don't let FOLO show the field: then write the token by hand again.

## A token or PIN by hand

1. Find the device's own `id` in the answer to `curl.exe "http://127.0.0.1:8778/api/v1/providers"`. The commands and addresses here use port **8778**, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then. On Linux, write `curl` in place of `curl.exe`.
2. Stop the node.
3. Copy `secrets.json` from the data folder (`folo status` shows it as `data`) to a private place, and open the copy to check that it is whole. No backup holds this file.
4. In `secrets.json`, add the device under `providers`. Keep everything else as it is:

   ```json
   "providers": {
     "<device id>": {"token": "<Hyperion token>"}
   }
   ```

   For a WLED, write `{"pin": "<PIN>"}`. If the device is listed already, add the field to its entry.
5. Start the node. If it says that `secrets.json` can't be read, stop it and put the copy back.
6. When the device shows as connected, delete the copy. It holds all of the controller's secrets.
