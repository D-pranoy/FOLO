# Pairing and connect codes

Status: Draft · Implementation: Partial (the node's identity; source invites, join requests with finding controllers over mDNS, client connect codes and approval requests, with their UI. Not built: scanning a QR code)

Decided in [ADR-0008](../decisions/ADR-0008-networking-pairing-and-encryption.md) and [ADR-0009](../decisions/ADR-0009-client-access.md). Every code here works as a link, as a QR code, or as pasted text.

## Identity

- Each node has a static **X25519** key pair (for Noise), stored in `secrets.json` with owner-only permissions.
- **Node id:** the lowercase base32 encoding ([RFC 4648](https://www.rfc-editor.org/rfc/rfc4648#section-6): `a`–`z` and `2`–`7`, no padding) of the first 10 bytes of `BLAKE2s(public_key)` (BLAKE2s-256), giving 16 characters.
- **Fingerprint shown to users:** the node id in four groups of four, for example `k3xq-2mfa-q7tc-4pzr`.

## Source invite

Issued by a controller (`POST /api/v1/sources/invites`). Single use, valid for 10 minutes by default. A handover invite may allow several uses for a short period.

```
folo://join?v=1&c=<controller id>&pk=<controller public key, base64url>&a=<addr>[,<addr>…]&s=<secret, base64url, 16 bytes>&e=<expiry, unix seconds>&n=<controller name, url-encoded>
```

- Accepted as a QR scan or paste in the source's UI, by `folo join <code>`, or through `FOLO_JOIN=<code>`. `folo join` without a code reads it from standard input, which keeps it out of the process list and the shell's history.
- **Proof:** the source proves possession of `s` in the handshake, over the finished Noise handshake's hash ([source link](source-link.md#handshake)). `s` itself never goes over the wire.
- **Addresses:** `a` holds `host:port` entries, IPv6 addresses in brackets, in the order to try them: the names the controller's Host check accepts ([ADR-0040](../decisions/ADR-0040-pairing-by-invite.md) D4).
- **Reading a code:** every field above must be there once, `c` must be the node id of `pk`, and a code is at most 2,048 characters. Unknown fields are ignored.
- **Expiry** is the controller's to judge, by its own clock. Restarting the controller ends its invites (ADR-0040 D3).
- **Treat invites like passwords.** They are shown only to admins.

## Join request

For a source without an invite ([ADR-0045](../decisions/ADR-0045-join-request-verification.md)):

1. A person at the source picks a controller from the list of those found over mDNS, whose TXT records include `pk`, or types the address and public key that the controller shows ([ADR-0058](../decisions/ADR-0058-picking-a-controller-to-ask.md)). The source then sends one join request.
   - The list proves nothing: anyone can use any name. The controller's fingerprint, on its own screen, says which entry it is.
2. **Both screens show the same 6-digit code.** Neither side, nor anyone in between, can choose it ([source link](source-link.md#join-requests)). Different codes mean that someone is in between: don't confirm.
3. An admin approves the request on the controller (Sources → Requests), **and** a person at the source confirms the code there. Only then does either side keep the other's key.

A request expires after 10 minutes. A controller takes at most 10 an hour, over all sources; invites always work.

## Client connect code

Issued by a controller for one client (`POST /api/v1/clients`, admin scope), with a name and a scope:

```
folo://connect?v=1&n=<controller name>&a=<addr>[,<addr>…]&k=<client key>&f=<controller id>
```

- The client stores the host entry: name, addresses, key and controller id. **A browser stores no key:** its entry has the name, the addresses and the controller id, and the key is typed or pasted once on that controller's own page, which keeps a session cookie ([user interface](../architecture/ui.md#hosts-in-a-browser)).
- The client key is sent as a bearer token over LAN HTTP. The controller id is kept so the connection can be upgraded to encrypted transport later.
- **Addresses:** `a` holds `host:port` entries, as in a [source invite](#source-invite): the allowed hosts, then the computer's names on the LAN ([ADR-0044](../decisions/ADR-0044-client-access-in-detail.md) D10). A code is at most 2,048 characters.
- **Client keys:** 32 random bytes, base64url encoded, prefixed with `folo_c_`. The controller stores the SHA-256 of the whole key, in hexadecimal. Revocable per client. Scopes: `control` and `admin` ([which requests need which](client-api.md#scopes)).
- **Master admin key:** in the format of a client key, with the `admin` scope, made on a controller's first start and kept in the owner-only file `master-key` in the data folder. `folo token show` prints it and `folo token rotate` replaces it; it is never logged (ADR-0044 D2). Meant for recovery.

## Approval-based client pairing

For clients that can't scan a code, such as the Home Assistant integration:
1. The client calls `POST /api/v1/auth/requests` with its name and a random request id (4 to 64 characters out of `A`–`Z`, `a`–`z`, `0`–`9`, `-` and `_`), and shows the id to its user.
2. An admin approves or rejects the matching request in FOLO's UI, and chooses the key's scope: `control` unless they say otherwise.
3. The client's pending call returns the outcome, with the key when it was approved. Requests expire after 3 minutes, and end when the client hangs up ([client API](client-api.md#approval-requests)).
