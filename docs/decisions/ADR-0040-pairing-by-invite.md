# ADR-0040: Pairing by invite, in detail

Status: Accepted
Date: 2026-12-23

## Context

[ADR-0008](ADR-0008-networking-pairing-and-encryption.md) decides that a source pairs with a one-time invite over Noise IK, and [source link](../specs/source-link.md#handshake) gives the formulas. Building it ([RB-16](../runbooks/m7-network.md#rb-16-source-pairing-and-link) steps 1 to 3) showed a contradiction and some gaps:

- The proof is `HMAC-SHA256(invite_secret, handshake_hash)`, and the documents carried it in the payload of the source's Noise message. Noise defines the handshake hash as the value at the end of the handshake (its section 11.2, channel binding), and the hash covers that payload, so the proof can't be inside it. The same goes for the verification code in the controller's payload.
- The hash that exists before the first message is the same in every handshake with a controller. A proof over it would be bound to nothing, and Noise says that a first message's payload can be replayed.
- The documents don't say where invites, pinned controllers and waiting invites are kept, which addresses an invite holds, what `folo join` talks to, or how either end notices that the other is gone.

## Decision

- **D1.** **The handshake payloads follow the Noise messages.** Both Noise handshake messages have empty payloads, and an empty prologue. The source's payload is then the first message in the encrypted channel, and the controller's payload the answer to it. Both are JSON. `handshake_hash` is the final hash. The formulas stay as they were.
- **D2.** **Identity comes from the key, never from the payload.** The controller takes the source's node id from the static key the handshake proved, refuses a payload that names another id, and pins the key in `sources.json`. The client API doesn't change a pinned key.
- **D3.** **Invites are kept in memory only.** Restarting the controller ends them. At most 64 are usable at a time. An invite ends when either the computer's clock or the monotonic clock says so. Checking a proof and taking a use are one step. The controller's clock alone decides on expiry; the source doesn't judge `e`.
- **D4.** **An invite lists the addresses the Host check accepts,** because no other address would work: `127.0.0.1` while remote access is off, else `remote_access.allowed_hosts`. With remote access on and no allowed host, no invite is issued. When [RB-15](../runbooks/m7-network.md#rb-15-client-access) step 1 adds the LAN names to the allowlist, invites get them too.
- **D5.** **The source keeps its pairing in `secrets.json`:** the invite until it is used or refused, and the owner's id, name, public key and addresses. An invite is dropped only when the controller refuses it inside the encrypted channel, so nobody else on the network can make a source give it up. Before dropping it, the source tries `connect`: the controller may have paired it and the answer been lost.
- **D6.** **`folo join` reaches the running node through its loopback API,** as `status` and `reload` do ([ADR-0034](ADR-0034-the-node-process.md) D5): `POST /api/v1/system/join`, for loopback clients only. A source that has an owner refuses an invite from another controller; a new one from the same controller pairs it again. `FOLO_JOIN` is read at the start of a foreground source without an owner, and ignored once it has one, so it can stay in a container's environment.
- **D7.** **Liveness:** the source sends a WebSocket ping every 5 s. Either end closes a link on which nothing arrived for 15 s. A new link from a paired source replaces its old one. The controller closes a link within a second when its source is no longer in `sources.json`.
- **D8.** **Limits on strangers:** a handshake has 5 s per message, messages from other machines are at most 65,535 bytes, and at most 16 other machines' connections can be in the handshake at once. A refusal gives no reason; the log has it, without any code, secret or proof.
- **D9.** **A source binds loopback only,** whatever `remote_access` says.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| The proof over the hash before the first message, in its payload | One round trip less; the payload stays where it was | The same proof in every handshake; replayable |
| A Noise PSK pattern with the secret as the key | The proof is part of Noise | Another pattern than ADR-0008 decided; the controller must know which invite to try before it can read the message |
| Invites in a file | They survive a restart | A password on disk, for ten minutes of use |
| All of the machine's addresses in an invite | Nothing to configure | The Host check refuses them until RB-15 |
| The source refuses an expired invite itself | An earlier error | A wrong clock on the source would refuse good invites |

## Consequences

- The handshake takes two round trips. It happens once per link.
- Pairing over the LAN needs remote access on and this controller's name or address in `remote_access.allowed_hosts`, until RB-15.
- `secrets.json` gains `pairing`, and the client API gains `/system/join` (version 1.5.0). Both are additions. The messages of the source link keep their contents, so its contract version stays.
- **Still open, for join requests (RB-16 step 4):** a 6-digit code over the final hash can be forced. Someone between both nodes can try keys of their own until both screens show the same digits, about a million tries. Step 4 must settle this first, for example by having each side commit to a random value before the code is made.
