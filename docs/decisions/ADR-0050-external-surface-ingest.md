# ADR-0050: External surface ingest

Status: Proposed
Date: 2026-12-24

## Context

[ADR-0008](ADR-0008-networking-pairing-and-encryption.md) D1 puts ingest on the controller's port, and [RB-16](../runbooks/m7-network.md#rb-16-source-pairing-and-link) step 8 asks for `/api/v1/ingest/surfaces` with scoped tokens, and for local ingest on sources over loopback. A program outside FOLO (a game, a script, another lighting tool) then drives a surface as a source does. The documents say that much and leave open:

- what a token is, where it is kept, what it reaches and who may make one
- how a frame finds its surface: a frame names an index, which `config.apply` assigns on the source link, and an ingesting program gets no `config.apply`
- limits on size, rate and connections
- which source wins: an ingesting program sends no `activity` notification, and without one it would lose to the ambient light
- what the program is told
- what local ingest feeds. The [pipeline](../architecture/pipeline.md#inputs-in-a-source) calls it an input of the effect engine, but no effect reads frames or signals from outside.

## Decision

### Tokens

- **D1.** An **ingest token** is `folo_i_` and 32 random bytes in base64url. It is shown once, when it is made. `clients.json` keeps its SHA-256 only, in a list of its own, `ingest_tokens` (at most 64), so backups leave it out as they do client keys.
- **D2.** A token opens an ingest endpoint and nothing else, and no other key opens one: a client key, a session, the master admin key and being on loopback don't. Its `kind` is `surfaces` (made on a controller) or `local` (made on a source), and each endpoint takes its own kind only. A token without a kind is a `surfaces` one without surfaces, which reaches nothing.
- **D3.** `GET` and `POST /ingest/tokens` and `DELETE /ingest/tokens/{id}` list, make and revoke them. All three need `admin`, the listing too. A token can't be changed: its scope is what was approved when it was made. The audit log has a line for each one made or revoked, as for every admin request.
- **D4.** **A `surfaces` token is bound to 1 to 16 surfaces, each by its zone's id and its own**, which must exist when it is made. A surface id alone isn't enough: ids are unique within a zone only, and a `control` key may edit a zone's surfaces. The token's id, `ingest-` and 8 hexadecimal characters, is its **source id** in the compositor.
  - Making a token adds that id at the **end** of the `sources` of each of its surfaces, and revoking takes it out. So the program shows up in the priority list like any source, where people move it, and a new token doesn't take a surface from a source that is active on it.
  - **Except on a surface that blends its sources** (`blend_sources`): there every active source shows at once, mixed by maximum, so a program that sends white covers the scene from last place. The UI says so where a token is made.
  - A frame counts only when the token is bound to the surface **and** the surface lists the token. The first is the permission and only an admin gives it. The second is the priority.
  - **The zone is the limit of a token's reach.** Its frames go to the surface of that zone, never to one with the same id elsewhere, whichever zones are active. Which lights a zone drives (`targets`) only an admin changes. Within the zone, a `control` key may still change what the surface is and where it is mapped, as for any source.
  - A binding whose surface is renamed, moved to another zone or deleted reaches nothing, and the list says so (`exists`). It counts again when that zone has a surface with that id again.

### The connection

- **D5.** The token goes in the request's `Authorization: Bearer` header and is checked **before** the upgrade. It is never taken from the URL, which ends up in logs, nor from a first message, so nobody holds a WebSocket without a token.
- **D6.** Wrong tokens count towards the address's backoff ([ADR-0044](ADR-0044-client-access-in-detail.md) D5). A right one doesn't clear it, or a program with a token could go on guessing client keys. The count is by address, so programs behind one address (a proxy, a container's gateway, or one computer for local ingest) share it: enough wrong tokens from one make the others wait up to 60 s before they can connect. Open connections stay. The Host, Origin and client-address checks come first, as for every request.
- **D7.** A token has **one connection** at a time. A new one replaces the old one, as a paired source's link does, so a program that lost its connection isn't locked out by it.
- **D8.** **What the program is told** is one JSON message, `surfaces`: for each of its surfaces the frame index, its zone's id and its own, published size and whether its zone is active, with the staleness time and the useful frame rate. It is sent first, again when any of it changes, and at most once a second after a frame of the wrong size. The index of a surface is its place in the token, so it never changes. The program isn't told names, other surfaces, other sources, or whether it is the one shown.
- **D9.** The node pings every 10 s and closes a connection on which nothing arrived for 30 s.
- **D10.** **Closing:** 1008 with a fixed reason for a token that was revoked, a connection that was replaced, a message that isn't allowed and a program that sends too fast; 1009 for a message that is too large; 1001 when the node stops. A program shouldn't reconnect by itself after 1008.

### Frames

- **D11.** Each message is one binary surface frame in the [source link's layout](../specs/source-link.md#surface-frames), without the type byte, as on the live channel. The check is **strict**: magic, version 1, a known pixel format, flags with the key frame bit and no other (so no LZ4), reserved fields of zero, a payload of exactly the size the header gives, and an index the token has. Anything else, a text message included, **closes the connection**. A frame of another size than the surface's is only **dropped**, because the surface may have changed while it was on its way.
- **D12.** **Signals aren't taken yet**, on either endpoint: nothing reads them.
- **D13.** **Newest wins.** The node keeps one frame per surface and takes it at its next output step, at most 1/60 s later. The sequence number has to grow, as on the source link. It starts over with each connection.
- **D14.** **Limits:** a message has at most 110,620 bytes, the header and the largest published canvas (128 × 72) in `rgbf32`. A connection may send 120 messages a second for each of its surfaces, and saves up at most 10 s' worth, so a burst after a stall passes. The count belongs to the **token**, so connecting again doesn't start it over, and each connection costs as much as 60 messages.
- **D15.** The surface's **`master`** is applied to each frame as it is taken, and values are clamped to 0–255 (NaN is 0). The engine has `master` in its frames already, while a program outside doesn't know it. Everything after the compositor applies as to any source.
  - **The flash limiter is off by default** ([ADR-0033](ADR-0033-flash-limiter-off-by-default.md)). Only in a zone where it is on does it hold back what a program sends. In every other zone, whoever has a token can make the lights strobe at full brightness, which is a danger to people with photosensitive epilepsy.
  - So the UI warns where a token is made, and names the chosen zones whose limiter is off. A program can't change the setting, nor can a `control` key.
- **D16.** **Activity and staleness:** a program counts as **active** on a surface from its first frame until none arrived for 500 ms, however dark its frames are. Then the surface goes to the next source in the list, and the zone's silence begins. When the connection ends, its frames are forgotten at once. A program that has nothing to show stops sending. While it sends black, a zone on `auto` never goes to its ambient light, even from last place and with the music silent.

### Revoking

- **D17.** Revoking a token drops its frames and closes its connection at once. It is on disk before the answer, so a crash right after can't bring the token back; the same goes for client keys. When it can't be saved, the answer is 500 `internal`: the token is revoked in the running node, and asking again tries to save it. A token that goes away in another way (`folo reload` after an edit) loses its connection within a second.

### Local ingest on a source

- **D18.** `GET /api/v1/ingest/local` works in the source role only (403 `not_a_source` on a controller, whose own endpoint serves loopback too). It takes clients from loopback that use a loopback name, and answers any other with 403 `loopback_only`, whatever token they have, before it looks at the token. The token is a `local` one, made with the same requests on the source.
  - **A `local` token doesn't protect against programs on that computer.** It tells them apart, so that one can be taken away. Loopback clients need no key ([ADR-0009](ADR-0009-client-access.md) D4), so any program there, of any user, can already use the whole local API. It can therefore make itself a token and replace the frames of every surface assigned to the source, and make another when that one is revoked. The audit log and the token list on the source show it; the controller sees one source, as before.
- **D19.** A `local` token isn't bound to surface ids: the controller assigns a source its surfaces and may change them at any time. It reaches the surfaces assigned to this source now, and no others.
- **D20.** **What it feeds:** while a surface has a fresh local frame, the node sends that to its controller **in place of the engine's** for the surface. With several programs on one surface, the token made first wins. The controller sees one source, as before.
  - The node numbers what it sends so that a change between the engine and a program never goes back in sequence.
  - It reports the source as active while any local frame is fresh. That counts for all of the source's surfaces: its other ones also win over lower-priority sources and stay without their ambient light meanwhile.
- **D21.** An index keeps its surface for the length of a connection. A surface that is assigned later gets the next free index.

### Logs

- **D22.** The log has a token's id, when it connects and when and why it ends (at most one line of each in 10 s for a token), with a fixed text for why. It never has the token, its hash, its name, frame data or anything else the program sent.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| A third client-key scope, `ingest` | One list, one format | Every route would have to refuse it; a mistake opens the API to a lighting script |
| Tokens in `secrets.json` | Owner-only file | It keeps secrets the node needs back; only a hash is needed here. Client keys set the precedent. |
| Surfaces chosen by the program, by id in the first message | No index | Another message to authenticate and check; the scope has to be checked there again |
| Bound to surface ids alone, as a source's assignment is | One id for each surface | Another zone can have, or be given, the same id: a `control` key could move a token's reach to lights no admin chose |
| A new token goes first in the priority | The program shows at once | Making a token takes the lights from what runs |
| The token's place in the priority left implicit | One document to write | The priority list wouldn't show what drives the surface |
| The token in the URL or the first message | Works from a browser page | URLs are logged; unauthenticated WebSockets need limits of their own. A page can be served by a small program that holds the token. |
| Dropping malformed frames | More forgiving | Hides a broken program, which then streams for nothing |
| Local frames as an input that a layer of the effect engine draws | Effects on top of them | Needs an engine input and a layer kind; can come later without changing the endpoint |
| Local tokens in a file, as the launch token is in the environment | No request to make one | A secret on disk; programs differ and need revoking one by one |

## Consequences

- `clients.json` gains `ingest_tokens`. An older node drops the list, which revokes the tokens.
- The client API gains three requests and two WebSocket endpoints answer, all additions. The machine-readable contract of the ingest channels loses signal frames, which nothing ever took.
- Tokens cross the LAN over plain HTTP, as client keys do ([ADR-0009](ADR-0009-client-access.md) D7). Someone who captures one can draw on its surfaces until it is revoked, and nothing else.
- **Open, for the owner to decide:** whether local ingest gets a setting in `node.toml` that turns it off. Until then it is there on every source, and is used once a program has a token.
- **Provisional, for the owner to confirm:** a new token goes last in the priority (D4); a program counts as active however dark its frames are (D16); a program that sends black keeps the ambient light away (D16); a local program replaces the engine's frames rather than feeding a layer (D20).
