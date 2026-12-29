# Send a request to the API

Status: Accepted

The new UI doesn't have a screen for everything yet. The guides here say so where it happens, and give the request to send instead. This page shows how. The full list of requests is in the [client API](../specs/client-api.md).

- Send requests from the computer that runs the controller. There, `127.0.0.1` needs no key. In the [Docker image](docker.md) every client needs a key, this computer too. Another device needs a [client key](remote-access.md).
- The address is `http://127.0.0.1:8778/api/v1/...`. The examples use port **8778**, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then.
- The examples use `curl`. Windows 11 and most Linux systems have it. They are written for Windows, where PowerShell needs `curl.exe`. On Linux, write `curl`. The option `--json` needs curl 7.82 or newer.

**Read something:**

```
curl.exe "http://127.0.0.1:8778/api/v1/zones"
```

**Change something.** A `PUT` overwrites what is there, so first [make a backup](../operations/backup-and-restore.md#make-a-backup) and [check it](../operations/backup-and-restore.md#check-a-backup). Then save the item to a file, edit the file, and send it back:

```
curl.exe -o zone.json "http://127.0.0.1:8778/api/v1/zones/<zone id>"
curl.exe -X PUT --json "@zone.json" "http://127.0.0.1:8778/api/v1/zones/<zone id>"
```

- `PUT` replaces the whole item. A field you leave out goes back to its default. **A zone's flash limiter is the exception:** without `flash_limiter` in the file, the zone keeps its own. Turning it off needs the header `If-Match` with the current `revision` of the zones, or FOLO refuses the request. So change only what you mean to, and leave the rest as it was.
- Every request that changes something needs the header `Content-Type: application/json`, also one with no body. `--json` sends it. For a request with no body, add `-H "Content-Type: application/json"`.
- An answer with `"error"` in it says what is wrong. Nothing was changed.
- Open pages of the UI show the change by themselves.
