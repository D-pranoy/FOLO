# Phones, other devices and remote access

Status: Accepted

At first, only the computer that runs FOLO can open it. **Remote access** lets other devices on your home network in, with a key each. The [Docker image](docker.md) starts with remote access on, and asks everyone for a key.

The commands and addresses here use port **8778**, as in [Run FOLO from source](run-from-source.md). A node started without `--port` uses 8777: change the number everywhere then. On Linux, write `curl` in place of `curl.exe`.

- **Home network only.** FOLO refuses devices with a public address. Don't forward its port in your router.
- **Not encrypted.** Pages and keys travel as plain HTTP. Someone who can listen in on your network could copy a key. Use it on a network you trust. (The link between two FOLO computers is encrypted.)

## What works today

| | |
|---|---|
| Programs and scripts with a key | Work |
| Other computers as [sources](second-computer.md) | Work. They need remote access on, but no key |
| **FOLO's page in the browser of a phone or another computer** | Works, with a key: enter it or the connect code on the **Sign in** page |
| Adding a device from the UI, with a QR code | Works: **System → Devices with access → Add a device** |
| The desktop app and an Android app | Not built yet |

## Turn on remote access

1. On the controller, open **System → Remote access**, switch on **Other devices on this network may use FOLO**, and press **Apply**.
2. Restart FOLO.
3. Allow the port in the firewall of the controller. FOLO doesn't do that by itself yet. On Windows, in PowerShell as administrator:

   ```
   New-NetFirewallRule -DisplayName "FOLO" -Direction Inbound -Protocol TCP -LocalPort 8778 -Profile Private -Action Allow
   ```

   The rule works on networks that Windows calls private.

   On Linux, if a firewall is on, allow incoming TCP connections to port 8778 from your home network's addresses only, such as `192.168.1.0/24`. With `ufw`: `sudo ufw allow from 192.168.1.0/24 to any port 8778 proto tcp`.

FOLO now answers to the computer's name, that name with `.local`, and its private IP address: `http://<name>.local:8778/`. If your network has another name for the computer, add it under **Other names for this computer**, one a line, and press **Apply**. Names count at once.

To turn remote access off, use the same switch, and restart. Keys stay, but nobody else gets in.

**Without the page:** find the home folder of the node: `folo status` shows it as `home`. In it, open `node.toml`, or make it, and add:

```toml
[remote_access]
enabled = true
allowed_hosts = ["folo.home.example"]
```

`folo reload` applies a change to `allowed_hosts`. A change to `enabled` needs a restart. Starting the node with `--remote-access on` turns remote access on for one run.

## Give a device a key

Give each device a key of its own, so that you can take one back without touching the others. Turn on remote access first, or the connect code holds no address that others can reach. Then, on the controller or on a device with the scope `admin`:

1. Open **System → Devices with access**. Under **Add a device**, type a name, such as "Kitchen tablet".
2. Choose what it may do: **Everyday use** (the scope `control`) or **Admin**.
3. Press **Add a device**. FOLO shows a connect code, as a QR code and as a link.
4. On the device, open one of the addresses that FOLO shows, and paste the link on the **Sign in** page.
5. Press **Done, hide the code**.

| Scope | May |
|---|---|
| `control` | Everyday use: scenes, brightness, zones on and off, player controls. It can't rename or resize a zone that sends its changes to a Hue bridge |
| `admin` | Everything: devices, sources, keys, backups |

**The code is shown this once.** It is a link with the key, the addresses and the controller's id. Treat it like a password. The key itself is the part after `k=`, up to the next `&`. It starts with `folo_c_`.

A program sends the key with each request, in the header `Authorization`. To try it, put this line in a file, `key.txt`, so that the key doesn't stay in the shell's history:

```
Authorization: Bearer <key>
```

```
curl.exe -H "@key.txt" "http://<name>.local:8778/api/v1/state"
```

Delete the file afterwards.

**Take a key back:** in **System → Devices with access**, press **Remove** beside the device, and confirm.

The device is out at once. If a key was lost or copied, see [replace keys](../operations/rotate-keys.md).

## Let a program ask for a key

A program can ask for a key itself, and you approve it. The planned Home Assistant integration will do this.

1. The program asks with its name and an id that it shows you, and waits (`POST /auth/requests`).
2. **System → Devices asking for access** lists who is waiting. **Check that the id is the one the program shows.**
3. Choose what it may do, press **Approve**, and confirm. **Reject** refuses it. After 3 minutes the request ends by itself.

## If a device can't get in

| Answer | Meaning |
|---|---|
| No answer at all | Remote access is off, the node wasn't restarted, or the firewall blocks the port |
| `client_not_allowed` | Remote access is off, or the device has a public address |
| `host_not_allowed` | FOLO doesn't know the name you used. Use the IP address, or add the name to `allowed_hosts` |
| `unauthorized` | The key is missing, wrong or was taken back |
| The **Sign in** page comes back | The controller restarted, or the key was taken back. Sign in again |
| `insufficient_scope` | This needs a key with the scope `admin` |
| `too_many_attempts` | Several wrong keys came from this device. Wait a minute |
