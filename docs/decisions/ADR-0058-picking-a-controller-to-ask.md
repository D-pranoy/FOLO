# ADR-0058: Picking a controller to ask

Status: Proposed
Date: 2026-12-25

## Context

[ADR-0045](ADR-0045-join-request-verification.md) lets a source ask a controller to let it in without an invite. The request needs the controller's address and public key. The source could already look for one controller by its pinned key ([discovery](../architecture/control-plane.md#discovery)), but nothing listed the controllers there are, and no controller showed its own key. A person had to know both.

mDNS proves nothing. Anyone on the LAN can answer with any name, with a real controller's key and wrong addresses, or with thousands of answers. A list of what was found is therefore a list of claims.

## Decision

- **D1.** **A search runs when a person asks for it,** for 3 seconds: `POST /system/controllers/discover`, on a source, for loopback clients only. It is a `POST` because it sends packets: a page on another site can make a browser send a `GET`. There is no constant browsing. One search runs at a time, and who asks meanwhile gets its answer. With `discovery.enabled` off there is none (409 `discovery_off`).
- **D2.** **One entry per key.** A search keeps 64 answers. Answers with the same key are one entry, with at most 64 addresses. They are shared out one of each answer in turn, its IP addresses before its name, so forged answers don't push out one that the search kept, whatever they say. `more` on an entry says that some of its addresses were left out. When they disagree about the name, the entry has none: FOLO doesn't guess which one is right. `more` on the list says that the search was full, so that a controller, or an entry's right address, may be missing.
- **D3.** **A name is only a label.** A fingerprint and a name each have a place of their own, in the UI, in the command line and on the controller: the fingerprint first, then the name, marked as what the other side calls itself. Without a name the place says "no name", never the fingerprint. A name with the look of a fingerprint in it counts as none. Every list says that anyone can use any name, and no list marks an entry as known, right or recommended. Two entries may have the same name, and the order says nothing.
- **D4.** **Names are plain text of at most 64 characters:** without control characters, line breaks, invisible characters and marks that change the direction of writing, with single spaces, and with at most two accents on a letter, as a pile of them draws over the lines around it. The search does this, for every reader; the command line does it again before it prints.
- **D5.** **A command picks by fingerprint,** all 16 characters, never by name or by a number from an earlier list, because both can point elsewhere a moment later. The search is then for that id alone (`{id}` in the request), so answers for other keys don't fill it, and `folo ask` says so when many claim to be that one. `folo ask` without one shows a numbered list, and its numbers count for that list only.
- **D6.** **A request may give several addresses.** `POST /system/join-request` takes `addresses` beside `address` for a controller that a search found, also when there are no others. The source dials them side by side, for 10 seconds at most, and goes on with the first one where the handshake proves the key. No request has been sent until then, so ADR-0045's exchange and limits stay as they are. Only that address is kept, as the IP address and port that were dialled.
  - **They lead only to the LAN.** Whoever answered decides what a `.local` name resolves to, so a name is looked up once, held to the rule for IP addresses in an answer, and only what is left is dialled ([discovery](../architecture/control-plane.md#discovery)). Loopback and public addresses are not.
  - A request without `addresses` has one that a person typed. An IP address or another name is dialled as it is.
  - **A `.local` name is held to the LAN either way,** also one that a person typed, because anyone on the LAN can answer for it and a client may have left `addresses` out. Its IP address is kept, not the name. It doesn't work when the name leads only to loopback, IPv6 link-local or public addresses: type the IP address then.
  - **A relay can become that address:** someone who passes the connection on to the real controller passes the handshake too, and may be faster. They can't read or change anything, but they can cut the link, and here no older address is kept to fall back to. The source then looks for the key again over mDNS; with `discovery.enabled` off it doesn't, and has to be paired again, best with an invite, which lists the controller's own addresses.
- **D7.** **A person is asked to confirm the code.** `folo ask` shows it, and takes only the typed word `yes` for a confirmation. Anything else cancels the request. What was typed before the code was on the screen is thrown away, so an early or pasted `yes` doesn't count, and while it waits for the code it says so. Where old input can't be thrown away, `folo ask` doesn't run.
  - It refuses to run when its input or output isn't a terminal, so that nobody confirms a code they never saw by piping or redirecting.
  - That guards against accidents, not against programs: one on the source's own computer can use a pseudo-terminal, or call the loopback API, which trusts everything that runs there.
- **D8.** **A controller shows who it is:** `GET /system/identity` (admin) and `folo identity` give its name, fingerprint, public key and addresses, the addresses as in an invite. With them a person can ask without mDNS (`folo ask --address … --public-key …`), or compare the fingerprint in the list with the controller's own.

The 6-digit code of ADR-0045 stays the only proof, however the controller was picked. An equal fingerprint says which entry to pick; it doesn't replace the code.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Browse all the time and keep a list | The list is there at once | Traffic nobody asked for; forged entries pile up; a second thing to expire |
| One entry per answer | Shows exactly what came | A real controller appears twice as soon as someone copies its key, and the person has to try each |
| Mark entries that share a name | Warns about a copy | An entry without the mark looks proven, and a similar name escapes it |
| Pick by name, `folo ask tv` | Short | The name is what a forger chooses |
| Ask by fingerprint and address, without the key | Less to type | The handshake needs the key, and fetching it over HTTP trusts whoever answers |
| Show the key only in the invite | Nothing to build | An invite is a password; the key and address aren't secret |

## Consequences

- The client API gains two endpoints and one optional field (1.10.0). Nothing changes on the source link.
- **What is left:** a flood of forged answers can fill a search before the real one comes, so that the real controller, or its address, is missing. `more` says so, and invites and `folo identity` work without a search. Once a person picks a forged entry, the source opens connections to up to 64 addresses that a stranger chose, on ports they chose, and sends each a request to open a source link. All are private or link-local addresses: other machines of the LAN, or this computer's own address there, but not its loopback or the internet.
- The setting stops every search. A Docker container without host networking finds nothing, and uses an invite or `folo identity`.
- **Tests:** forged, duplicate and oversized answers; a search that is off; several addresses with an impostor among them, of which only the proven one is kept; a confirmation that isn't `yes`. They run on loopback and never on the LAN.
