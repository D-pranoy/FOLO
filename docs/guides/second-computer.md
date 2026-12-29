# Add a second computer

Status: Accepted

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

**The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**. FOLO drives no light until someone has answered this warning. Do this on the controller: its zones have the limiter, whichever computer draws them.

One computer is the **controller**: it drives the lights. Another computer can be a **source**: it listens to its own sound, draws the scenes and sends the colours to the controller. Its sound never leaves it.

In this guide `folo` is the node. From a checkout, write `uv run cargo run -p folo-node --` in its place ([run FOLO from source](run-from-source.md)). If you use `--home` or `--port`, give them to every command.

The commands and addresses here use port **8778**, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then.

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

**Step by step:** **Add a source, step by step** on the controller's **Sources** page leads through the invite, a name and the zones.

**Is this the right controller?** Before it joins, the page shows the controller's name and a fingerprint of four groups, such as `k3xq-2mfa-q7tc-4pzr`. On the controller, **Sources → This controller** and `folo identity` show its own fingerprint. They must be the same.

## Let it drive a zone

A new source draws nothing until it is given a zone.

On the controller, in **Sources → Priority**, find the zone's surface, and pick the source under **Add a source…**. The source then draws that surface by itself.

**Which computer wins?** In **Priority**, the first source in the list that has sound drives the lights. When it goes quiet, the next one that has sound takes over with a short fade.

You choose what the source listens to on the controller: **Sources**, then the card of that computer. The controller needs the source to be connected to list its sound devices.

**Without its controller,** a source listens to nothing, captures nothing and draws nothing. It keeps its last settings, and starts again as soon as the controller is back.

## Join without an invite: the 6-digit code

A source can also ask to join. Both screens then show the same 6-digit code. An admin approves on the controller, and a person at the source confirms.

1. On the controller, open **Sources**. **This controller** shows its fingerprint. Keep the page open.
2. On the second computer, open `http://127.0.0.1:8778/`. In **Sources → Join without an invite**, press **Look for controllers**.
3. Find the fingerprint that the controller shows, and press **Ask to join** beside it. Don't go by the name: anyone on the network can use any name.
4. If nothing is found, type the controller's address and public key from **This controller**, and press **Ask to join**.
5. Both computers now show a code: the controller under **Sources → Requests**. If the codes are the same, press **The codes match** on the second computer, and **The codes match, let it in** on the controller. If not, press **The codes differ** or **Reject**.

A request ends after 10 minutes. The controller needs remote access on.

**In a terminal:** `folo identity --port 8778` on the controller shows its fingerprint, address and public key. On the second computer, `folo ask --port 8778` lists the controllers it finds, asks the one you pick, shows the code, and waits for you to type `yes`. An admin still approves on the controller's page. `folo ask --cancel --port 8778` ends a request that was left open.

What the code protects:
- Someone on your network could sit between the two computers and pretend to each to be the other. The two screens would then show **different** codes.
- So compare the codes with both screens in view, or by phone with someone you know. **If they differ, don't confirm.**
- Nothing is paired until both people have said yes.
- Nobody can choose the code. FOLO allows 10 tries an hour, so guessing doesn't help.

The code is no secret and no password. It only shows that the two computers talk to each other directly.

## Remove a source

On the controller, open the source's card in **Sources** and press **Unpair**. Its link ends at once. Cancel any invite that it could still use.

A source that is connected then forgets the controller too. If it was a controller before it joined, it becomes one again. One that isn't connected keeps its side of the pairing: before it can join another controller, it must [forget the old one](../operations/recover-a-source.md).

## Turn a controller into a source, and back

Do this in a browser on the computer that is to change.

**Into a source:**
1. On the other controller, create an invite: one use for this computer, and one more for each source that should move with it.
2. On this computer, open **System → Join another controller**, paste the invite, and press **Continue**.
3. If this controller has sources, **Move them to …** hands them over. The page says what became of each.
4. Press **Become a source of …**, and confirm. Its zones, scenes and devices are kept, but nothing here drives the lights any more. FOLO starts over, and this page then opens on this computer only.

**Back into a controller:** press **System → Leave controller**, and confirm. The zones, scenes and devices it had are back. Remove it from the other controller too.

If FOLO says that the role is fixed, it was started with `--role` or the variable `FOLO_ROLE`. Change it there.
