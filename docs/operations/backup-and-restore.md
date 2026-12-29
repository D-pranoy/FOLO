# Back up and restore

Status: Accepted

For the person who runs a controller. The rules behind this are in the [client API](../specs/client-api.md#backup-and-restore).

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

FOLO drives no light until someone has answered this warning.

A restore can turn lights on. FOLO keeps the flash limiter on where it is on now. A zone that isn't there now can come back without it, unless you chose it for all zones. So [check it afterwards](#restore-a-backup).

The commands and addresses here use port **8778**, as in [Run FOLO from source](../guides/run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then. On Linux, write `curl` in place of `curl.exe`.

**With the [Docker image](../guides/docker.md):** write 8777 for the port. Every request needs a key, on the same computer too. `folo` runs inside the container: in the checkout's `docker` folder, write `docker compose exec folo folo` in place of `folo`, as in `docker compose exec folo folo status`. All data is in the volume at `/data`.

## What a backup holds

| In it | Not in it |
|---|---|
| Zones with their flash limiter, scenes, and the presets you saved | Hue pairings, WLED PINs, Hyperion tokens |
| Devices and their addresses | The controller's identity and the pairing of its sources |
| Sources and their settings | Client keys and the master admin key |
| Installed packs | `node.toml` |

A backup holds no secrets, but it names the addresses of your devices. Keep it private.

## Make a backup

In the UI: **System → Backup and restore → Download backup**.

From a script on the controller:

```
curl.exe -OJ "http://127.0.0.1:8778/api/v1/system/backup"
```

This writes `folo-backup-<date and time>.zip`. From another computer it needs a key with the scope `admin`.

FOLO makes no backups by itself. Make one, and check it, before anything that deletes or replaces something.

## Check a backup

Do this right after making it, while what it holds still exists.

1. List what is in the file. On Windows:

   ```
   tar.exe -tf "<file>.zip"
   ```

   On Linux, use `unzip -t "<file>.zip"`, which also tests every part.
2. The list must have `folo-backup.json`, `zones.json`, `show.json`, `providers.json` and `sources.json`. Your saved presets are under `library/local/my-presets/`.
3. Look into one, on Windows with `tar.exe -xOf "<file>.zip" zones.json` and on Linux with `unzip -p "<file>.zip" zones.json`. You should see the names of your zones.
4. On Windows, also test every part: extract the file into a new, empty folder, with `tar.exe -xf "<file>.zip" -C "<empty folder>"`. It must end without an error.

If a step fails, the backup is no good: make a new one before you go on. Keep the file on another disk or computer.

## Restore a backup

1. **[Make a backup](#make-a-backup) of what is there now, and [check it](#check-a-backup).** A restore can't be undone in any other way.
2. **If someone there is sensitive to flashing light,** switch the lights off at the wall, or let them leave the room, until step 4 is done. Zones that were on in the backup are on right after the restore.
3. **System → Backup and restore**, choose the file, press **Restore** and confirm.
4. **Check the flash limiter,** if anyone in the room needs it. FOLO keeps it on where it was on before the restore. A zone that wasn't there then can come back without it, unless you chose it for all zones. Open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), press **Start** or **Back** until you see **Flashing lights**, and press **Turn on the flash limiter for all zones**.

Step 3 from a script:

```
curl.exe -H "Content-Type: application/zip" --data-binary "@<file>.zip" "http://127.0.0.1:8778/api/v1/system/restore"
```

- **All or nothing.** FOLO checks the whole file first. If something is wrong with it, nothing changes.
- **Everything is replaced:** zones, scenes, devices, sources and packs become exactly those of the backup. **Presets** you saved after the backup are gone.
- **Sources** that are paired now and are in the backup stay paired. Sources that joined after the backup was made are unpaired, and so are those that were unpaired since. They need a [new invite](../guides/second-computer.md#3-join-with-an-invite).
- **Devices** keep the keys this controller has for them.
- If the computer stops in the middle, the node finishes the restore when it starts again.

A backup from a newer FOLO is refused. Update first.

## Move to another computer

Keep the old computer's folders until the new controller works.

**With a backup.** The new controller gets an identity of its own.
1. Make a backup on the old controller, and check it. Then stop the old node.
2. Install FOLO on the new computer, start it once, and restore.
3. Check the flash limiter, as after any restore. FOLO asks the photosensitivity warning again on the new computer, and its lights stay off until someone has answered it.
4. Pair Hue bridges again, and enter Hyperion tokens and WLED PINs again.
5. On the new controller, [turn on remote access](../guides/remote-access.md#turn-on-remote-access), restart it, and allow its port in the firewall. A backup doesn't hold this setting, and without it new keys and invites hold no address that another device can reach.
6. Make new client keys.
7. **On each source,** stop the node, run [`folo pair reset`](recover-a-source.md#reset-the-pairing), and start it again. Then give it a new invite. Without the reset, a source refuses the new controller, because it still belongs to the old one.

**With everything.** The new node then *is* the old one: sources and keys work on.
1. Stop the old node.
2. Copy its whole home folder, and its data folder if that is another one (`folo status` shows them as `home` and `data`). Check the copy: it must have as many files as the original, and `zones.json` must open.
3. Start the new node with the copy.

This copy holds every secret, so treat it like a password. **Never run both.** Sources look for the controller at the addresses from their invite, so give the new computer the old one's name or address. When those don't answer, a source also looks for the controller on the network by its key, if both have `discovery.enabled` on and the network lets such searches (mDNS) through. **With Docker,** the folder to copy is the volume at `/data`: stop the container first, and see [data and backups](../guides/docker.md#data-and-backups).

## When the node doesn't start

An error that names a `.json` file means that the file is damaged, or from a newer FOLO. The node never changes such a file.

**Did you run a newer FOLO on this folder before?** Then nothing is damaged: run the newer version again. Go on only if that isn't it.

**Is it `secrets.json`?** Then don't follow the steps below. This file is in no backup. If you have a copy of it, put that in its place. Without one, move the damaged file away and start the node. It makes a new identity. Then:
- Pair Hue bridges again, and enter Hyperion tokens and WLED PINs again.
- On each source, stop the node, run [`folo pair reset`](recover-a-source.md#reset-the-pairing), start it, and give it a new invite.
- Client keys go on working: they are in `clients.json`.

**Any other file.** A restore needs a running node, so:

1. **Copy the whole data folder** to another place, and check the copy: as many files as the original, and the undamaged ones open. `folo status` shows the folder as `data`.
2. **Move any `studio.json` out** of the home folder, and out of the folder you start the node from. Without `zones.json`, a node imports a `studio.json` it finds there, and overwrites `show.json`, `providers.json`, `sources.json` and your presets with it. Don't delete the file.
3. Move the damaged file out of the data folder.
4. Start the node. The missing file starts empty.
5. Restore your last good backup, and check the flash limiter.

What a restore can't bring back:
- **If `clients.json` was the damaged file,** all client keys are gone. Make new ones.
- **If it was `sources.json`,** every source is unpaired and needs a [new invite](../guides/second-computer.md#3-join-with-an-invite). They need no reset, because the controller is still the same one.
