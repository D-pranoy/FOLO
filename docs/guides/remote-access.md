# Phones, other devices and remote access

Status: Accepted

At first, only the computer that runs FOLO can open it. **Remote access** lets other devices on your home network in, with a key each.

The commands and addresses here use port **8778**, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then. On Linux, write `curl` in place of `curl.exe`.

- **Home network only.** FOLO refuses devices with a public address. Don't forward its port in your router.
- **Not encrypted.** Pages and keys travel as plain HTTP. Someone who can listen in on your network could copy a key. Use it on a network you trust. (The link between two FOLO computers is encrypted.)

## What works today

| | |
|---|---|
| Programs and scripts with a key | Work |
| Other computers as [sources](second-computer.md) | Work. They need remote access on, but no key |
| **FOLO's page in the browser of a phone or another computer** | **Not built yet.** The page loads, but has no place to enter a key, so it stays at "Can't reach FOLO" |
| Adding a device from the UI, with a QR code | Not built yet. Make keys [through the API](#give-a-device-a-key) |
| The desktop app and an Android app | Not built yet |

Until the sign-in page exists, another **computer** can open FOLO through SSH, if the controller runs an SSH server:

```
ssh -L 8778:127.0.0.1:8778 <user>@<controller>
```

Then open `http://127.0.0.1:8778/` there. If that computer runs FOLO itself, for example as a source, its port 8778 is taken: write `-L 8779:127.0.0.1:8778`, and open `http://127.0.0.1:8779/`. FOLO takes you for someone at the controller itself, so you can change everything.

## Turn on remote access

1. Find the home folder of the node: `folo status` shows it as `home`. In it, open `node.toml`, or make it, and add:

   ```toml
   [remote_access]
   enabled = true
   ```

2. Restart the node. Starting it with `--remote-access on` does the same for one run.
3. Allow the port in the firewall of the controller. FOLO doesn't do that by itself yet. On Windows, in PowerShell as administrator:

   ```
   New-NetFirewallRule -DisplayName "FOLO" -Direction Inbound -Protocol TCP -LocalPort 8778 -Profile Private -Action Allow
   ```

   The rule works on networks that Windows calls private.

   On Linux, if a firewall is on, allow incoming TCP connections to port 8778 from your home network's addresses only, such as `192.168.1.0/24`. With `ufw`: `sudo ufw allow from 192.168.1.0/24 to any port 8778 proto tcp`.

FOLO now answers to the computer's name, that name with `.local`, and its private IP address: `http://<name>.local:8778/`. If your network has another name for the computer, add it:

```toml
allowed_hosts = ["folo.home.example"]
```

`folo reload` applies a change to `allowed_hosts`. A change to `enabled` needs a restart.

To turn it off, set `enabled = false` and restart. Keys stay, but nobody else gets in.

## Give a device a key

Give each device a key of its own, so that you can take one back without touching the others. Turn on remote access first, or the connect code holds no address that others can reach. Then, on the controller, put this in `client.json`:

```json
{"name": "Kitchen tablet", "scope": "control"}
```

```
curl.exe --json "@client.json" "http://127.0.0.1:8778/api/v1/clients"
```

| Scope | May |
|---|---|
| `control` | Everyday use: scenes, brightness, zones on and off, player controls |
| `admin` | Everything: devices, sources, keys, backups |

The answer holds the `key` and a `connect_code`. **They are shown this once.** The key starts with `folo_c_`. The connect code is a link with the key, the addresses and the controller's id, for apps that can read it. Treat both like a password.

A program sends the key with each request, in the header `Authorization`. To try it, put this line in a file, `key.txt`, so that the key doesn't stay in the shell's history:

```
Authorization: Bearer <key>
```

```
curl.exe -H "@key.txt" "http://<name>.local:8778/api/v1/state"
```

Delete the file afterwards.

**Take a key back:** find its `id` with `GET /clients`, then:

```
curl.exe -X DELETE -H "Content-Type: application/json" "http://127.0.0.1:8778/api/v1/clients/<id>"
```

The device is out at once. If a key was lost or copied, see [replace keys](../operations/rotate-keys.md).

## Let a program ask for a key

A program can ask for a key itself, and you approve it. The planned Home Assistant integration will do this.

1. The program sends `POST /auth/requests` with its name and an id that it shows you, and waits.
2. On the controller, `GET /auth/requests` lists who is waiting. **Check that the id is the one the program shows.**
3. `POST /auth/requests/<id>/approve` gives it a key with the scope `control`. `/reject` refuses it. After 3 minutes the request ends by itself.

There is no page for this yet.

## If a device can't get in

| Answer | Meaning |
|---|---|
| No answer at all | Remote access is off, the node wasn't restarted, or the firewall blocks the port |
| `client_not_allowed` | Remote access is off, or the device has a public address |
| `host_not_allowed` | FOLO doesn't know the name you used. Use the IP address, or add the name to `allowed_hosts` |
| `unauthorized` | The key is missing, wrong or was taken back |
| `insufficient_scope` | This needs a key with the scope `admin` |
| `too_many_attempts` | Several wrong keys came from this device. Wait a minute |
