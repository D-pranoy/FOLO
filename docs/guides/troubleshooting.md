# Troubleshooting

Status: Accepted

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

**The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**. FOLO drives no light until someone has answered this warning.

## Look here first

- **Home** shows what FOLO hears and whether the zone's output works.
- **System → Status** shows the parts of FOLO. `folo-source` listens and draws, `folo-capture` reads the screen.
- **System → Logs** has the reason for most problems. Set the lowest level to `warn`.
- In a terminal, `folo status` shows the same, and where the log file is. From a checkout, write `uv run cargo run -p folo-node -- status`, with the same `--home` and `--port` as the node. Addresses in the guides use port 8778, and a node started without `--port` uses 8777.

## A dark strip, and everything else works

Go down this list:

1. **Did someone answer the photosensitivity warning?** Until then every page says "Light output is off until the photosensitivity warning is answered." Test patterns don't run either.
2. **Is there sound?** Most scenes are black in silence. Check the level meters in **Sources**.
3. **Does the zone play a scene?** Pick one in **Scenes → Gallery**.
4. **Is the zone on?** On **Home**, look for "Output on". If **Output** does nothing, another zone has the light: use **Zones → Edit → Turn the zone on**, and then **Take over**.
5. **Does the zone have several strips?** A built-in scene lights only one of them.
6. **Is Audio reactive off, or the brightness near 0?** With **Off** you see the ambient light only.
7. **Does the scene wait for a beat?** Beat segments stay dark until FOLO finds a steady beat, after a few seconds, and in music without one.
8. **Test the lights.** Anyone sensitive to flashing light should look away or leave the room first: **Zones → Edit → Test on the lights… → Identify**. If they pulse, the connection is fine and the reason is above. If not, it is the device:
   - **Hyperion:** another source may hide FOLO. See the priorities in **Devices → Settings on the device**, press **Automatic source**, and switch the component **AUDIO** off.
   - **WLED:** open its **Settings on the device** and read the warnings. Its own brightness may be 0.
   - **Hue:** see below.

## The Hue bridge

| What Devices shows | What to do |
|---|---|
| "in use by another app" | Stop Hue Sync or the other app. FOLO starts by itself soon after. To take over, see [Hue](hue.md#if-another-app-has-the-bridge) |
| "not paired with the bridge: press its link button" | [Pair it](hue.md#2-pair-it) |
| "the bridge doesn't accept the application key: pair again" | The key was removed on the bridge. Pair again |
| "the instance has no bridge id" | It was added by address, before FOLO asked the bridge for its id. Remove it, and pair it from **Search the network** |

If only some lamps stay dark, the zones that are on may need more than the 20 channels one stream holds. The log says so.

## No sound

Look at the text under **Sources → Audio**, and the meters.

- **"No live status for the input":** `folo-source` isn't running. If the log says "the effect engine (folo-source) can't start: program not found", start the node with `uv run`.
- **The meters don't move:** FOLO listens to another device than the one that plays. Pick it under **Listen to**. With an audio router such as SteelSeries Sonar, pick the real headphones or speakers it plays to.
- **Only one app:** FOLO waits until that app runs and plays. This choice needs Windows 10 version 2004 or newer.
- **Linux:** FOLO needs `libpulse0` and a running PulseAudio or PipeWire. It can't pick a single app: an app you choose is ignored.
- **Nothing is playing, says Music:** this doesn't stop the lights. It only means that your player doesn't tell the system what it plays.

## Screen sync

- **Linux asks for the screen again:** your set of screens changed. Pick the screen again. If it asks **every** time, look in the log for a warning about `systemd-run`: without it, some desktops can't remember the answer.
- **The colours froze:** the film or app may be [protected](screen-sync.md#protected-content). The zone then shows a banner. The lock screen and Windows' permission prompts also hide the picture until they close.
- **Nothing on Windows:** open Windows' settings, look for "Screenshots and screen recording" under privacy, and allow it for desktop apps. The zone's banner says when this is the reason, and has a link to the setting in a browser on that computer.
- **A yellow border around the screen** comes from Windows on some laptops. It is harmless.
- **It stopped on Linux:** if you ended the share, press **Try again** in the [wizard](screen-sync.md#set-it-up), or switch the screen off and on in **Sources**.

## A second computer doesn't come back

A source tries again by itself, at least once a minute. If the controller still shows it as **Offline**, read the log **on the source**:

| The log says | What to do |
|---|---|
| "refused this source: it isn't paired there any more" | It was unpaired, or a backup from before it joined was restored on the controller. Make a new invite, and [join again](second-computer.md#3-join-with-an-invite) |
| "refused the invite: it was used, has expired or isn't known" | Make a new invite. A restart of the controller ends old ones |
| "it didn't answer in time", or another network error | The controller is off, its remote access is off, the firewall blocks it, or its address changed |
| "it isn't the controller this source trusts, or it refused the handshake" | Another computer has that address now, or the controller got a new data folder. In that case reset the source's pairing before a new invite: [recover the source](../operations/recover-a-source.md) |

**Changed address:** a source keeps the addresses from its invite. When they stop working, it looks for its controller on the network, and links to it at the new address by itself. This doesn't work when `discovery.enabled` is off, or between networks that don't pass on such searches (mDNS), such as a Docker bridge network. Then give the controller a fixed address in your router, or join again with a new invite.

If the source is connected but its lights are dark, check that it is in the zone's list under **Sources → Priority**.

## A phone or browser is signed out

| What you see | What to do |
|---|---|
| The **Sign in** page after a restart of the controller | Sign in again with the key or the connect code. A restart ends every sign-in, but no key |
| The **Sign in** page at any other time | Sign in again. If FOLO doesn't know the key, it was removed: [add the device again](remote-access.md#give-a-device-a-key) |
| Anything else | [If a device can't get in](remote-access.md#if-a-device-cant-get-in) |

## FOLO doesn't start

| What you see | What to do |
|---|---|
| Exit status 3 | Another node uses the same home folder. Stop it, or use another `--home` |
| The port is taken | The studio or another node is running. Use another `--port` |
| An error that names a `.json` file | That file is damaged, or from a newer FOLO. FOLO doesn't change it. [Restore a backup](../operations/backup-and-restore.md#when-the-node-doesnt-start) |
| `/` says the build has no UI | Run `npm run build` in `ui`, then build the node again |

## Still stuck

Open an issue on GitHub with the lines from the log. Leave out addresses, names and keys. For a security problem, follow [SECURITY.md](../../SECURITY.md) instead.
