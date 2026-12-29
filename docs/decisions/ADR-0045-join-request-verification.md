# ADR-0045: Verification codes that can't be forced

Status: Accepted
Date: 2026-12-23

## Context

A source without an invite sends a join request to a controller it found over mDNS. mDNS isn't authenticated, so the source may be talking to someone in between, or to someone who only pretends to be a controller. People compare a 6-digit code on both screens to rule that out ([ADR-0008](ADR-0008-networking-pairing-and-encryption.md) D4).

Two things must not happen:

- **Someone else is paired in the source's place.** They could then feed the controller's zones and receive its configuration.
- **Someone else becomes the source's owner.** An owner configures the source, restarts it, reads its logs and approves its updates.

As specified, the code is made from the Noise handshake hash alone. That doesn't hold:

1. Someone in between answers the source with a key of their own, and opens a second handshake with the real controller.
2. The second handshake gives them the code the controller will show.
3. They then try ephemeral keys for their answer to the source until its hash gives the same 6 digits. That takes about a million tries, which one computer does within the handshake's time.

Longer codes only make this slower. Three things are needed: nobody may know the code while they can still change what goes into it, nobody may get many attempts, and a person must confirm on both sides.

## Decision

- **D1.** **Commit first, reveal later.** After both Noise messages, inside the encrypted channel:
  1. The source sends its handshake payload with `purpose: {kind: join_request, commitment}`. The commitment is `BLAKE2s("folo-commit" ‖ handshake_hash ‖ source_nonce)`, over 32 random bytes that it keeps to itself.
  2. The controller answers `result: pending` with `nonce`, 32 random bytes of its own. It sends no code.
  3. The source sends `{nonce: source_nonce}`.
  4. The controller checks it against the commitment.
- **D2.** **The code** is made from `BLAKE2s("folo-verify" ‖ handshake_hash ‖ source_nonce ‖ controller_nonce)`: the hash's first 8 bytes as a big-endian number, modulo 1,000,000, so the number's last 6 decimal digits, with leading zeros. Each side works it out itself and shows it. It never goes over the link.
- **D3.** **Each side fixes its part before it learns the other's.** The one in between has to give the source a controller nonce before the source reveals its own, and has to commit to the controller before it sees the controller's. Neither can be changed afterwards, so one attempt matches with a chance of one in a million.
- **D4.** **Attempts are few, and aborted ones count.**
  - An attempt counts when the controller sends its nonce, whether or not a reveal follows. From then on the other end can know the code and drop the link when it doesn't match.
  - The controller sends at most 10 nonces in any 60 minutes, over all sources and addresses. After that it answers `rejected`.
  - It keeps at most 8 requests, one per source key and 2 per address. A request without its reveal takes one of these places, and ends after 5 s.
  - A request expires 10 minutes after its nonce. A source sends one request each time a person asks for it, never by itself, also not when the link drops.
- **D5.** **The source shows its code only after step 3,** and the controller lists a request only after step 4.
- **D6.** **A person confirms on both sides.**
  - An admin approves the request on the controller. A person at the source confirms there that the codes match. Whoever does this has both screens in view, or is on the phone with someone who does. Both dialogs say so, and in neither is the confirming button the default.
  - After the person at the source has confirmed, and not before, the source sends `{confirmed: true}`.
  - The controller pins the source's key and answers `ok` only when it has both the approval and this message, and the pairing is on disk (ADR-0041 D3).
  - The source pins the controller's key, and takes any other message from it, only after both its own person's confirmation and `ok`. When its person says that the codes differ, or nobody confirms within the 10 minutes, it closes the link and keeps nothing.
- **D7.** **An approval is for one handshake.** It names the request and its code, and pins the key of that handshake. A dropped link ends the request, on both screens. A new request has new nonces and a new code, and never takes the place of one on screen: while a source key has a request, another from the same key is `rejected`.
- **D8.** **Anything out of order ends the link,** and nothing is pinned. There is no way back to the old code. Either side closes the link on:
  - a commitment or nonce that is missing, or isn't exactly 32 bytes after decoding (the hashed values have no length fields, so this keeps them unambiguous)
  - a nonce that doesn't fit the commitment, or a second reveal
  - `pending` with a `verification_code`
  - `ok` before `pending`, or before the source sent `confirmed`; `confirmed` before the reveal
  - any other message before `ok`, except `rejected` and the link's heartbeat (a Noise message with an empty plaintext), which both ends send from `pending` on

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Longer codes | No new messages | 12 digits only cost the attacker more computers, and people compare them badly |
| SPAKE2 with a typed code | Well studied | Rejected in ADR-0008: no audited library in Rust and Python; a code must be typed |
| Invites only | Nothing to build | No pairing from a list of found controllers |
| Both sides commit | Symmetric | Another round trip without a gain: the second side is bound by answering before the reveal |
| Count only requests that were revealed | Dropped links cost nobody anything | The one in between aborts every attempt that doesn't match, unseen and without a limit |
| Approve on the controller only | One click less | Anyone who answers the mDNS search can say `ok` and own the source |

## Consequences

- **What is left:** someone in between has at most 10 attempts during one request of a person, a chance of about 1 in 100,000. The two people who compare the codes carelessly are the larger risk.
- **The limit can be used up on purpose.** Anyone on the network can send 10 requests an hour and so block join requests. That is accepted: invites don't depend on it, and the controller's Requests page says when the limit is reached and offers an invite instead.
- The count is kept in memory. Restarting the controller starts it again, which nobody can do from the network.
- The source link gains fields and two messages, and `verification_code` leaves the controller's payload. No build has join requests, but the field is in the contract, so its version goes up.
- The source needs a place to show the code and confirm it: its local UI, and for machines without one a command that shows the code and asks.
- [Source link](../specs/source-link.md#handshake) and [pairing and connect](../specs/pairing-and-connect.md#join-request) change with the step that builds it.
- **Tests:**
  - both sides agree on the code, and someone in between gets two different ones
  - aborts before the reveal use up the limit, and so does a reveal that never comes
  - `ok` without the source's confirmation closes the link and pins nothing; so does a confirmation without an approval, for the controller
  - every case of D8, with 31 and 33 bytes for each value
  - a dropped link ends an approved or listed request, and a second request of the same key doesn't replace the first
