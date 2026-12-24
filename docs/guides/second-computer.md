# Add a second computer

Status: Accepted

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

**The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**. Do this on the controller: its zones have the limiter, whichever computer draws them.

One computer is the **controller**: it drives the lights. Another computer can be a **source**: it listens to its own sound, draws the scenes and sends the colours to the controller. Its sound never leaves it.

In this guide `folo` is the node. From a checkout, write `uv run cargo run -p folo-node --` in its place ([run FOLO from source](run-from-source.md)). If you use `--home` or `--port`, give them to every command.

The commands and addresses here use port **8778**, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then. On Linux, write `curl` in place of `curl.exe`.

## 1. Let the controller be reached

1. On the controller, [turn on remote access](remote-access.md#turn-on-remote-access), and restart it.
2. Allow its port through the firewall, as that page says.

Both computers can use port 8778. Only two nodes on **one** computer need a port and a home folder each.

A source needs no open port. It always calls the controller, and its own page answers on the source itself only.

## 2. Start the source

On the second computer:

```
folo --role source --port 8778
```

To make this last, put `role = "source"` in the `node.toml` in its home folder. If this computer was a controller before, its zones and devices are kept, and sleep while it is a source.

## 3. Join with an invite

1. On the controller, open **Sources → Add a source** and press **Create invite**. It works once, for 10 minutes, unless you choose otherwise.
2. Copy the link to the second computer. **Treat it like a password.** Whoever uses it first can send light to your zones.
3. On the second computer, do one of these:
   - open its page, `http://127.0.0.1:8778/`, and paste the link under **Sources → Join a controller**
   - run `folo join --port 8778`, and paste the link when it asks. This keeps the link out of the shell's history
   - start the node with the link in the variable `FOLO_JOIN`. It is used once, and ignored after that

The controller's **Sources** page then lists the new source as **Connected**. From now on the two find each other again after a restart.

**If the source belonged to another controller before,** or to this one before it was set up new, [reset its pairing](../operations/recover-a-source.md#reset-the-pairing) first. It refuses the invite otherwise.

An invite ends when the controller restarts. You can cancel an open one under **Add a source**.

**Is this the right controller?** Before it joins, the page shows the controller's name and a fingerprint of four groups, such as `k3xq-2mfa-q7tc-4pzr`. `folo status` on the controller shows its own fingerprint as `id`. They must be the same.

## Let it drive a zone

A new source draws nothing until it is given a zone.

1. On the controller, in **Sources → Priority**, find the zone's surface, and pick the source under **Add a source…**.
2. **Not built yet:** the UI can't tell the source to draw that surface. [Send it through the API](api-requests.md), on the controller, after you [made a backup](../operations/backup-and-restore.md#make-a-backup) and [checked it](../operations/backup-and-restore.md#check-a-backup):
   1. Get the ids of the zone's surfaces from `GET /zones`, and the id of the source from `GET /sources`.
   2. Save the source with `curl.exe -o source.json "http://127.0.0.1:8778/api/v1/sources/<source id>"`.
   3. Add the surface ids to its list `surfaces`.
   4. Send it back with `curl.exe -X PUT --json "@source.json" "http://127.0.0.1:8778/api/v1/sources/<source id>"`.

**Which computer wins?** In **Priority**, the first source in the list that has sound drives the lights. When it goes quiet, the next one that has sound takes over with a short fade.

You choose what the source listens to on the controller: **Sources**, then the card of that computer. The controller needs the source to be connected to list its sound devices.

## Join without an invite: the 6-digit code

A source can also ask to join. Both screens then show the same 6-digit code. An admin approves on the controller, and a person at the source confirms.

**Not built yet:** no page and no command does this, so it needs requests on both sides ([client API](../specs/client-api.md#source-invites-and-joining)). Use an invite for now.

What the code protects:
- Someone on your network could sit between the two computers and pretend to each to be the other. The two screens would then show **different** codes.
- So compare the codes with both screens in view, or by phone with someone you know. **If they differ, don't confirm.**
- Nothing is paired until both people have said yes.
- Nobody can choose the code. FOLO allows 10 tries an hour, so guessing doesn't help.

The code is no secret and no password. It only shows that the two computers talk to each other directly.

## Remove a source

On the controller, open the source's card in **Sources** and press **Unpair**. Its link ends at once. Cancel any invite that it could still use.

The source keeps its side of the pairing. To join another controller, it must [forget the old one](../operations/recover-a-source.md).

## What isn't built yet

- Finding controllers in a list.
- A "Join another controller" button on a controller, and "Leave controller" on a source.
- Keeping the last scene while the controller is away: after a restart, a source draws nothing until it is connected.
