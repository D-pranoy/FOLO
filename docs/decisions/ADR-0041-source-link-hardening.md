# ADR-0041: Hardening the source link

Status: Accepted
Date: 2026-12-23

## Context

A review of pairing by invite ([ADR-0040](ADR-0040-pairing-by-invite.md)) found weak spots:

- Liveness (its D7) counts WebSocket pings, which aren't encrypted. Someone on the network can send them, and so keep a link looking alive whose other end is gone.
- The 16 places for handshakes (its D8) are shared by all other machines, so one machine can take them all.
- A controller that couldn't write `sources.json` said `ok` anyway. A crash then left a source that believed it was paired.
- A source that couldn't read `secrets.json` for a moment took itself for unpaired and stopped trying.
- An invite on a command line shows in the process list and the shell's history.

## Decision

- **D1.** **The heartbeat is a Noise message with an empty plaintext.** Each end sends one every 5 s, and closes the link when no message has decrypted for 15 s. WebSocket pings are answered but count for nothing. This replaces ADR-0040 D7's pings; the rest of D7 stays.
- **D2.** **At most 4 of the 16 handshakes come from one address, and at most 12 from one IPv6 /64 network.** A machine can use any address of its /64 network, but the whole local network is usually in the same one, so its neighbours keep shares of their own, and 4 places stay out of its reach. This adds to ADR-0040 D8.
- **D3.** **`ok` means that the pairing is on disk.** When the controller can't write it, it takes the pairing back, gives the invite its use back and closes the link without an answer. Only `sources.json` matters here: another document that can't be written doesn't stop a pairing. It doesn't say `rejected`, which would make the source drop a good invite. The source tries again.
- **D4.** **A source that can't read its pairing keeps trying,** with the link's backoff. Only a `secrets.json` that was read and holds no pairing means that there is none.
- **D5.** **Pairing, unpairing and restoring a backup run one at a time,** each until it is on disk. A restore brings no access back: a source keeps its key only when the same key is paired at that moment. This adds to [ADR-0038](ADR-0038-content-library.md) D27.
- **D6.** **`folo join` without a code, or with `-`, reads it from standard input.**

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| The `status` notification as the heartbeat | Nothing new | It goes one way only; the source couldn't tell that its controller is gone |
| 4 places for a whole /64 network | One machine can't take more by changing its address | It could keep every other IPv6 source out, with 4 connections |
| One handshake per address | The strictest | Several sources behind one address, such as containers, would hold each other up after a restart |
| Answer `pending` when the pairing can't be written | An explicit answer | `pending` means a waiting join request |

## Consequences

- A build without D1 is dropped after 15 s. No release has one, so the contract version stays.
