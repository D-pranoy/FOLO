# Replace client keys and the master admin key

Status: Accepted

Who holds which key is in [governance](../process/governance.md#key-custody). How keys work is in [pairing and connect](../specs/pairing-and-connect.md#client-connect-code).

**When:** a device was lost or sold, a key was seen by someone else, or someone with access left. Keys don't run out by themselves.

The commands and addresses here use port **8778**, as in [Run FOLO from source](../guides/run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then.

## A client key

A key can't be changed. Make a new one, then take the old one back. Do it on the controller, or on a device with the scope `admin`.

1. **System → Devices with access** lists the keys, each with its name, what it may do, and when it was last used.
2. [Make a new key](../guides/remote-access.md#give-a-device-a-key) for the device, and enter it there.
3. Take the old one back: press **Remove** beside it, and confirm.

Its sessions end at once, and its open connections within a second. **If a key was stolen, do step 3 first.**

**If a stolen key had the scope `admin`,** deleting it isn't enough. Whoever had it could make other ways in. Look for entries you don't know, and remove them:
- keys: **System → Devices with access**, then **Remove**
- programs that wait for a key: **System → Devices asking for access**, then **Reject**
- open invites: **Sources → Add a source**, then **Cancel invite**
- paired sources: their card in **Sources**, then **Unpair**
- tokens of other programs: **Sources → External ingest tokens**, then **Revoke**

The `audit:` lines in the log show [what the key was used for](#look-for-misuse). Replace the master admin key only if someone could read the controller's files: no key can read it over the network.

## The master admin key

A controller makes this key on its first start, for emergencies. It can do everything, from any device on the network while remote access is on. It is in the file `master-key` in the data folder, readable only by its owner.

| | |
|---|---|
| Show it | `folo token show` |
| Replace it | `folo token rotate` |

- **With the [Docker image](../guides/docker.md):** in the checkout's `docker` folder, write `docker compose exec folo folo token show`, and `rotate` in the same way. The data folder is the volume at `/data`.
- Both work whether or not the node runs. Give them the `--home` or `--service` of the node.
- The new key counts at once, and the old one stops working at once.
- `rotate` prints the new key. Update every place where you used the old one.
- Exit status 1 with "there is no master admin key yet": the controller never ran in that home folder. `show` says this on a source too, which has no master key.
- Don't use `rotate` on a source: it writes a key that nothing uses.

Use the master key only to get back in. Give programs a client key of their own.

## Look for misuse

The node's log has a line that starts with `audit:` for each login, and for each change that needs `admin`. It says who did it: `local` for the controller itself, `master` for the master key, or the client's id. It never holds a key.

## If the controller's files were copied

Replacing these keys isn't enough then. The copy also holds the controller's identity and the keys of your devices.

1. On the old controller, [make a backup](backup-and-restore.md#make-a-backup) and [check it](backup-and-restore.md#check-a-backup). It holds no secrets. Then stop the node.
2. On a clean computer, start a node with an empty home folder, and [restore](backup-and-restore.md#restore-a-backup) the backup. It has an identity of its own.
3. On the new controller, [turn on remote access](../guides/remote-access.md#turn-on-remote-access), restart it, and allow its port in the firewall. The backup doesn't hold this setting, and without it new keys and invites hold no address that another device can reach.
4. **On each source,** stop the node, run [`folo pair reset`](recover-a-source.md#reset-the-pairing), start it, and give it an invite from the new controller. Don't leave one out: until its reset, a source still trusts whoever has the copied identity.
5. Make new client keys.
6. Make the copied device keys useless, on the devices:
   - **Hyperion:** delete the old token in Hyperion's own page, and make a new one.
   - **WLED:** change the settings PIN.
   - **Hue:** pair the bridge again. FOLO can't cancel its old key: that key works until it is removed on the bridge itself.
