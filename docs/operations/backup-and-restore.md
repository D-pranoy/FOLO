# Back up and restore

Status: Accepted

For the person who runs a controller. The rules behind this are in the [client API](../specs/client-api.md#backup-and-restore).

## What a backup holds

| In it | Not in it |
|---|---|
| Zones, scenes and presets | Hue pairings, WLED PINs, Hyperion tokens |
| Devices and their addresses | The controller's identity and the pairing of its sources |
| Sources and their settings | Client keys and the master admin key |
| Installed packs | `node.toml` |

A backup holds no secrets, but it names the addresses of your devices. Keep it private.

## Make a backup

In the UI: **System → Backup and restore → Download backup**.

From a script on the controller:

```
curl.exe -OJ "http://127.0.0.1:8777/api/v1/system/backup"
```

This writes `folo-backup-<date and time>.zip`. From another computer it needs a key with the scope `admin`.

FOLO makes no backups by itself. Make one before you update, import a `studio.json`, or restore another backup.

## Restore a backup

1. Make a backup of what is there now. A restore can't be undone.
2. **System → Backup and restore**, choose the file, press **Restore** and confirm.

From a script:

```
curl.exe -H "Content-Type: application/zip" --data-binary "@<file>.zip" "http://127.0.0.1:8777/api/v1/system/restore"
```

- **All or nothing.** FOLO checks the whole file first. If something is wrong with it, nothing changes.
- **Everything is replaced:** zones, scenes, devices, sources and packs become exactly those of the backup.
- **Sources** that are paired now and are in the backup stay paired. Sources that joined after the backup was made are unpaired, and so are those that were unpaired since. They need a [new invite](../guides/second-computer.md#3-join-with-an-invite).
- **Devices** keep the keys this controller has for them.
- If the computer stops in the middle, the node finishes the restore when it starts again.

A backup from a newer FOLO is refused. Update first.

## Move to another computer

**With a backup:** install FOLO on the new computer, start it once, and restore. Then pair Hue bridges again, enter Hyperion tokens and WLED PINs again, invite the sources again, and make new client keys. The new controller has an identity of its own.

**With everything:** stop the node and copy its whole home folder, and its data folder if that is another one (`folo status` shows them as `home` and `data`). The new node then *is* the old one: sources and keys work on. This copy holds every secret, so treat it like a password. **Never run both copies.** Sources look for the controller at the addresses from their invite, so give the new computer the old one's name or address.

## When the node doesn't start

An error that names a `.json` file means that the file is damaged, or from a newer FOLO. The node never changes such a file. A restore needs a running node, so:

1. Move the named file out of the data folder. Don't delete it.
2. Start the node from a folder that has no `studio.json` in it. The missing file starts empty. Without `zones.json`, a node imports the first `studio.json` it finds in its home or in the folder you start it from.
3. Restore your backup.

`secrets.json` is different: it isn't in any backup. Without it the controller gets a new identity, and every device and source must be paired again. Put back a copy of the file if you have one.
