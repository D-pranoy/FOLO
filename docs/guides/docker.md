# Run the controller in Docker

Status: Accepted

How to run a FOLO controller in a container, let your computers and phones reach it, and add the computers whose sound and screens your lights should follow. The image is for `linux/amd64` and `linux/arm64`. Why it is built the way it is: [ADR-0055](../decisions/ADR-0055-controller-image.md).

**You can't get lights working with this version yet.** You can start the controller, read its key and join a computer. Two parts are still missing:
- **Signing in on FOLO's page.** The page loads, but it can't ask for the key that every request needs here, so nothing on it works. The steps below that use the page can't be done yet; where there is another way, it is given as a command.
- **Lights that follow a joined computer.** The controller doesn't tell the computer yet what to draw for a zone, so the zone stays at its background colour.

**Where this stands:**
- No image is published yet ([RB-23](../runbooks/m8-release.md#rb-23-release-pipeline)). The commands below build it from a checkout of this repository. The image hasn't been run on real devices.

> **Photosensitivity warning.** Lights driven by FOLO can flash quickly and in patterns. For a small number of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.

**The flash limiter is off by default.** To turn it on: open FOLO's page, press **Open setup** at the bottom (on the first visit the setup opens by itself), go to **Flashing lights**, and press **Turn on the flash limiter for all zones**.

**In this version that button doesn't work with the image yet,** because the page can't ask for the key (above). Until it can, create every zone with the limiter on, [as below](#make-a-zone-with-the-flash-limiter-on).

## Before you start: keep it inside your LAN

FOLO is made for your own network. It speaks plain HTTP, and its rule that only LAN clients may connect works only while it sees each client's own address.

- **Don't forward its port** in your router, and don't open it to the internet in any other way.
- **Don't put a reverse proxy or a tunnel in front of it on the same machine** (nginx, Traefik, Caddy, cloudflared and the like), nor in a container that shares its network. To FOLO everybody then comes from this machine, so the LAN rule lets everybody in, and only the key is left between them and your lights.
- **Docker Desktop and rootless Docker aren't supported.** They hide where a client comes from, so FOLO's LAN rule does **nothing** there: whoever reaches the port gets as far as the key check. Host networking in Docker Desktop doesn't change that. If you run FOLO there all the same, only your router and the machine's firewall protect it.
- **To reach it from outside, use a VPN** into your network.
- **Every client needs a key**, on this machine too. That is stricter than FOLO on a desktop, for the reason above.

## What the container does

The container is a **controller**: it owns zones, scenes and lights, and serves the UI. It hears and sees nothing itself, because it has no effect engine and no screen capture. Every computer that plays music or shows something runs FOLO as a **source** and joins the controller with an invite ([roles](../architecture/control-plane.md#roles)).

## Start it

You need Docker Engine 25 or newer on Linux, with Compose. All commands below are run in the checkout's `docker` folder:

```
cd docker
docker compose up -d --build
docker compose ps
```

The status becomes `healthy` after a few seconds. FOLO listens on port `8777` of this machine. For another port, write `FOLO_PORT=8778` in a file named `.env` in this folder.

This uses `compose.yaml` and **host networking**: finding Hue bridges and WLED devices, and being found by sources, need multicast, and that doesn't pass a bridge network. If you can't use host networking, set up [a bridge network](#on-a-bridge-network) **before** the first start.

## The admin key

Every request needs a key, from this machine too. The first start makes the **admin key**, which may do everything. The log says that it exists and never shows it, because logs get copied and collected. Read it with:

```
docker compose exec folo folo token show
```

- Open `http://<address of this machine>:8777/` and use the key there.
- Treat it like a password: it crosses your network in plain HTTP ([security](../architecture/security.md)).
- `folo token rotate` in place of `folo token show` replaces the key at once.
- **For the commands below,** put it in a file that only you can read, on the Docker machine. That keeps it out of the shell's history and the list of running programs:

  ```
  (umask 077; printf 'Authorization: Bearer %s\n' "$(docker compose exec -T folo folo token show)" > ~/folo-key.txt)
  ```

  Delete `~/folo-key.txt` when you are done.

For a program, make a key of its own that can be revoked ([client API](../specs/client-api.md)).

## Answer the flash warning

> **This step needs a version that isn't here yet** (the flash warning hold, a proposed decision). With it, a new controller drives no light until somebody has answered the warning at the top of this guide, and an updated one asks once too. In a version without the command, skip this step.

Read the warning, then answer it in the browser or here, with the flash limiter `on` or `off`:

```
docker compose exec folo folo flash-warning --limiter on
```

Without `--limiter` the command only shows the warning and whether it was answered. No setting in the compose file can answer it for you.

## Add a computer

1. On the **Sources** page, create an invite. It works once, for 10 minutes. **The page can't do this yet.** On the Docker machine, with the [key file](#the-admin-key):

   ```
   curl -X POST -H @"$HOME/folo-key.txt" -H "Content-Type: application/json" http://<address>:8777/api/v1/sources/invites
   ```

   The answer's `code` is the invite. Treat it like a password until it is used.

2. On the computer, run FOLO as a source. It keeps running:

   ```
   folo --role source
   ```

   In a second terminal, give it the invite's code:

   ```
   folo join
   ```

   `folo join` reads the code from its input, which keeps it out of the shell's history.

   The computer needs no open port: it connects to the controller. The link is encrypted.

3. Now create your zones. A new zone follows the computers that are paired **at that moment**, the first one first. A zone that is older than its computer, or that comes from the backup of a FOLO on a desktop (it names the source `local`, which the image doesn't have), stays at its background colour. Choose its sources on the Sources page. **The page can't do either yet:** use the command below, and pair the computer first.

### Make a zone with the flash limiter on

```
curl -X POST -H @"$HOME/folo-key.txt" -H "Content-Type: application/json" -d '{"name": "Desk", "flash_limiter": {"enabled": true}}' http://<address>:8777/api/v1/zones
```

Check that the answer has `"flash_limiter":{"enabled":true}`. The zone has no lights in it yet; its `targets` are in the [configuration model](../specs/config-model.md).

## On a bridge network

For Linux machines where host networking isn't possible. It isn't a way to run FOLO on Docker Desktop, which [isn't supported](#before-you-start-keep-it-inside-your-lan).

Copy `bridge.env` to `.env` in the `docker` folder, and put this machine's address on your LAN in it, twice:

```
cp bridge.env .env
```

The `.env` file makes **every** command in this guide use the bridge network, `docker compose up` and updates included. Without it the same commands would move FOLO to host networking.

- **`FOLO_HOST`** is the address or name that others use for this machine. The container only knows its own address, so invites would otherwise lead nowhere. Give the machine a fixed address in your router. Don't use a name that is known on the internet: FOLO accepts requests for the name it is given here, so a proxy could pass strangers on.
- **Another port:** set `FOLO_PORT` in `.env`. The container and the host must use the same number, because invites hold it. Don't change only one side of `ports`.
- **Nothing is found by itself:** add Hue bridges and WLED devices by their address, and pair sources by invite.
- **IPv4 only:** the file publishes on `0.0.0.0`, or on the address in `FOLO_BIND`; the machine's LAN address is the best choice. Don't publish the port on IPv6 or take the address away: Docker hides IPv6 clients from FOLO, and the LAN rule would let the whole internet in.
- **Docker goes around `ufw`** for published ports, so a rule there doesn't close this one.

## Settings

Set them as variables in the compose file ([all of them](../architecture/control-plane.md#settings-layering)). The UI shows them locked.

| Variable | In the image | In the compose files |
|---|---|---|
| `FOLO_REMOTE_ACCESS_ENABLED` | not set, so `off` | `on` |
| `FOLO_REMOTE_ACCESS_ALLOWED_HOSTS` | not set | `FOLO_HOST` from `.env` |
| `FOLO_LISTEN_PORT` | not set, so `8777` | `FOLO_PORT` from `.env` |
| `FOLO_HOME` | `/data` | |
| `FOLO_ROLE` | `controller`, the only role the image can take | |
| `FOLO_LOCAL_SOURCE_ENABLED` | `off`; the image can't turn it on | |

Set the port with the variable and not with `--port`: the health check reads the variable.

With plain `docker run`, remote access is off until you turn it on:

```
docker build -f Dockerfile -t folo ..
docker run -d --name folo --network host -e FOLO_REMOTE_ACCESS_ENABLED=on -v folo-data:/data \
  --stop-timeout 20 --read-only --cap-drop ALL --security-opt no-new-privileges:true folo
```

Keep the 20 s: FOLO gives the lights back when it stops, and Docker's own 10 s can be too short for a Hue bridge.

## Data and backups

Everything is in the volume at `/data`: settings, zones, scenes, packs, logs, the node's identity and the keys.

- **A folder instead of a volume** must belong to user and group `65532`, as which the node runs: `sudo chown 65532:65532 <folder>`.
- **A copy of the volume holds secrets:** the node's private key, the admin key and the credentials of your lights. Keep it as safe as a password. The backup that FOLO makes itself holds none of them ([client API](../specs/client-api.md)).
- **One container for each volume.** A second one on the same volume exits with status 3.
- **Coming from the studio:** the image can't import a `studio.json`. Import it on a computer with a full FOLO, make a backup there and restore it in the controller.

## Update

The image is updated by Docker, not by FOLO. From a checkout:

```
git pull
docker compose up -d --build
```

Run it in the `docker` folder, as at the start. With a `.env` file from `bridge.env` it stays on the bridge network. The volume stays. Make a backup first: an older FOLO refuses documents that a newer one has written.

## If something is wrong

`docker compose logs folo` shows the log, and `docker compose exec folo folo status` the state. The image has no shell; `folo` is the only program in it.

| What you see | Check |
|---|---|
| Other machines can't connect | Is `FOLO_REMOTE_ACCESS_ENABLED` `on`? The status shows `listen 127.0.0.1` when it isn't. Is the port open in the machine's firewall? |
| `403` in the browser | The name in the address bar must be the machine's host name, that name with `.local`, a private IP address or a name in `FOLO_REMOTE_ACCESS_ALLOWED_HOSTS` |
| `401` on the same machine | That is normal: every client needs the key. `folo status` and the other commands in the container read it by themselves |
| `429` with a right key | Somebody at the same address keeps sending wrong keys. On a bridge network many clients can have one address. Keys that have worked there since the start go on working; a new one has to wait up to a minute, and maybe again. On a bridge network `docker compose exec folo folo status` works meanwhile. With host networking it can get the same answer when the guesses come from this machine. Look at the log for `audit:` lines, and find out who can reach the port |
| It restarts again and again, and the log says "the home's lock can't be taken: Permission denied" | A mounted folder doesn't belong to `65532:65532` |
| "this controller-only build can't be a source" | `FOLO_ROLE` is `source`. Run a full FOLO on that computer |
| A source keeps trying to connect | On a bridge network: `FOLO_HOST` is wrong, or `ports` has two different numbers. Make a new invite after correcting it |
| `unhealthy` | The log, and whether something else uses the port |
| On a bridge network it doesn't come back after a restart of the machine | Docker may have started before the network had the address in `FOLO_BIND`. Run `docker compose up -d` again. If it happens every time, set `FOLO_BIND=0.0.0.0` |
| No Hue bridge or WLED device is found | Host networking is needed for that; otherwise add them by address |
