# Set up WLED and Hyperion

Status: Accepted

FOLO's WLED and Hyperion support was tested with simulated devices. Read the [safety rules](../process/testing-policy.md#live-device-safety-rules) before the first try.

## WLED

1. In **Devices**, press **Search the network**, then **Add** beside your WLED. If it isn't found, use **Add by address** with its IP address or name.
2. Open **Settings on the device**. FOLO reads the device and lists what may cause trouble.
3. Look at **Realtime settings**. If there is a **Fix** button, it says what it would change:
   - receiving light data over the network is on
   - the lights are free again 2 seconds after FOLO stops
   - WLED doesn't dim or colour-correct FOLO's light a second time
4. [Make a zone](zones-and-scenes.md#make-a-zone). **Show lights** offers the whole strip, each segment, and the matrix if the device has one.

Good to know:
- **Pick the strip or its segments,** not both: they are the same LEDs.
- **Brightness** in **Settings on the device** is WLED's own. With "Force max brightness" off, it dims FOLO too.
- **White LEDs:** FOLO can drive them only when WLED's auto-white mode is Manual or Dual. In the other modes WLED makes the white itself.
- **"Use main segment only":** if this is on in WLED, FOLO can only drive the main segment.
- **When FOLO stops,** or its zone goes off, WLED shows its own effect again.
- **Settings PIN:** a WLED with a PIN takes FOLO's light, but refuses **Rename** and **Fix**. **Not built yet:** there is no field for the PIN. You can set it in the controller's `secrets.json` while the node is stopped, as `providers` → the device's id → `pin`.

In the same place you can switch the device on or off, rename it, restart it, and add, change or delete segments. FOLO says what will change, and asks first. Effects, presets and firmware stay in WLED's own page.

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

Hyperion needs an API token when its authentication is on and FOLO runs on another computer, or when its local authentication is on.

1. Make a token in Hyperion's own page.
2. FOLO can take the first one in **Settings on the device** only while Hyperion still lets it in without a token. So switch Hyperion's authentication off, enter the token in FOLO, then switch it on again. FOLO keeps the token in `secrets.json`.
