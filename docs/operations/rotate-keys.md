# Replace client keys and the master admin key

Status: Accepted

Who holds which key is in [governance](../process/governance.md#key-custody). How keys work is in [pairing and connect](../specs/pairing-and-connect.md#client-connect-code).

**When:** a device was lost or sold, a key was seen by someone else, or someone with access left. Keys don't run out by themselves.

## A client key

A key can't be changed. Make a new one, then take the old one back. There is no page for this yet, so do it on the controller [through the API](../guides/api-requests.md).

1. List the keys. Each has its `name`, `scope`, and when it was last used (`last_used`, in Unix seconds, noted at most every 10 minutes):

   ```
   curl.exe "http://127.0.0.1:8777/api/v1/clients"
   ```

2. [Make a new key](../guides/remote-access.md#give-a-device-a-key) for the device, and enter it there.
3. Take the old one back:

   ```
   curl.exe -X DELETE -H "Content-Type: application/json" "http://127.0.0.1:8777/api/v1/clients/<id>"
   ```

Its sessions end at once, and its open connections within a second. **If a key was stolen, do step 3 first.**

## The master admin key

A controller makes this key on its first start, for emergencies. It can do everything, from any device on the network while remote access is on. It is in the file `master-key` in the data folder, readable only by its owner.

| | |
|---|---|
| Show it | `folo token show` |
| Replace it | `folo token rotate` |

- Both work whether or not the node runs. Give them the `--home` or `--service` of the node.
- The new key counts at once, and the old one stops working at once.
- `rotate` prints the new key. Update every place where you used the old one.
- Exit status 1 with "there is no master admin key yet": the controller never ran in that home folder, or it is a source.

Use the master key only to get back in. Give programs a client key of their own.

## Look for misuse

The node's log has a line that starts with `audit:` for each login, and for each change that needs `admin`. It says who did it: `local` for the controller itself, `master` for the master key, or the client's id. It never holds a key.

If you fear that the controller's files were copied, replacing these keys isn't enough: the copy also holds the controller's identity and the keys of your devices. Then, on a clean computer, start with an empty home folder, restore a [backup](backup-and-restore.md), and pair everything again. FOLO can't cancel its old key on a Hue bridge: that key works until it is removed on the bridge itself.
