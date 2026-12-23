# ADR-0045: Verification codes that can't be forced

Status: Proposed
Date: 2026-12-23

## Context

A source without an invite sends a join request to a controller it found over mDNS. mDNS isn't authenticated, so the source may be talking to someone in between. People compare a 6-digit code on both screens to rule that out ([ADR-0008](ADR-0008-networking-pairing-and-encryption.md) D4).

As specified, the code is made from the Noise handshake hash alone. That doesn't hold:

1. Someone in between answers the source with a key of their own, and opens a second handshake with the real controller.
2. The second handshake gives them the code the controller will show.
3. They then try ephemeral keys for their answer to the source until its hash gives the same 6 digits. That takes about a million tries, which one computer does within the handshake's time.

Both screens show the same code, an admin approves, and the one in between is paired in the source's place. Longer codes only make this slower. The cure is that nobody can know the code while they can still change what goes into it.

## Decision

- **D1.** **Commit first, reveal later.** After both Noise messages, inside the encrypted channel:
  1. The source sends its handshake payload with `purpose: {kind: join_request, commitment}`. The commitment is `BLAKE2s("folo-commit" ‖ handshake_hash ‖ source_nonce)`, over 32 random bytes that it keeps to itself.
  2. The controller answers `result: pending` with `nonce`, 32 random bytes of its own. It sends no code.
  3. The source sends `{nonce: source_nonce}`.
  4. The controller checks it against the commitment, and closes the link when it doesn't fit.
- **D2.** **The code** is the first 6 decimal digits of `BLAKE2s("folo-verify" ‖ handshake_hash ‖ source_nonce ‖ controller_nonce)`: the hash's first 8 bytes as a big-endian number, modulo 1,000,000, with leading zeros. Each side works it out itself and shows it. It never goes over the link.
- **D3.** **Each side fixes its part before it learns the other's.** The one in between has to give the source a controller nonce before the source reveals its own, and has to commit to the controller before it sees the controller's. Neither can be changed afterwards, so one attempt matches with a chance of one in a million.
- **D4.** **Attempts are few.** The controller keeps at most 8 pending requests, one per source key and 2 per address, and makes at most 10 codes an hour. A request expires after 10 minutes. A source sends one request each time a person asks for it, never by itself.
- **D5.** **The source shows its code only after step 3,** and the controller lists a request only after step 4.
- **D6.** The one who approves must have both screens in view or be on the phone with someone who does. The dialog says so, and its default button isn't "Approve".

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Longer codes | No new messages | 12 digits only cost the attacker more computers, and people compare them badly |
| SPAKE2 with a typed code | Well studied | Rejected in ADR-0008: no audited library in Rust and Python; a code must be typed |
| Invites only | Nothing to build | No pairing from a list of found controllers |
| Both sides commit | Symmetric | Another round trip without a gain: the second side is bound by answering before the reveal |

## Consequences

- The source link gains fields and one message, and `verification_code` leaves the controller's payload. No build has join requests, but the field is in the contract, so its version goes up.
- [Source link](../specs/source-link.md#handshake) and [pairing and connect](../specs/pairing-and-connect.md#join-request) change with the step that builds it, and lose their warnings.
- Tests: a wrong reveal, a second reveal, a reveal that never comes, the limits, both sides agreeing on the code, and someone in between getting two different codes.
- **Before this is accepted,** someone other than its author should review D1 to D3.
