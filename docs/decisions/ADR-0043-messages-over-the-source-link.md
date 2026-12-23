# ADR-0043: Messages over the source link

Status: Accepted
Date: 2026-12-23

## Context

[Source link](../specs/source-link.md) lists the messages between a source and its controller. Sending them ([RB-16](../runbooks/m7-network.md#rb-16-source-pairing-and-link) step 5) left questions:

- A Noise message holds 65,519 bytes at most. A `config.apply` with a large scene, or an album cover, is longer.
- The effect engine speaks the same messages with its own node. The documents don't say how the node passes them on.
- They don't say what a source sends while its engine isn't running, or whose picture a client sees when several sources feed one surface.

## Decision

- **D1.** **Fragments.** A message that doesn't fit in one Noise message is sent in several. Each has the type byte `0x05`, a byte that is 1 on the last fragment and 0 on the others, and the next part of the message, which starts with its own type byte. The fragments of a message follow each other with nothing but heartbeats between them. A message is at most 16 MiB. A receiver closes the link on a longer one, on another message between fragments, and on a fragment of a fragment.
- **D2.** **The controller treats every source alike.** It builds each source's `config.apply` from the documents as it does for its own engine, sends it when it changes, and takes surface frames only after the answer.
- **D3.** **The source's node passes messages on.** It gives its engine the controller's configuration, and answers the controller at once. From then on it sends the newest of what its engine sent, at most 60 times a second; what was replaced meanwhile is dropped. It sends no surface frame on a link before that link's first `config.apply`.
- **D4.** **While its engine isn't linked,** the node sends `status` itself, once a second, with the engine's state under `workers`.
- **D5.** **Methods:** `config.apply`, `inputs.list`, `media.control`, `media.art` and `restart {component: engine}`. The others answer `-32601` until their steps, and `restart` of another component `-32602`.
- **D6.** **`surface:<id>` on the live channel** shows the first linked source that sends the surface: the node's own engine, then the others in the order of `sources.json`.
- **D7.** **Both ends read while they send.** A large configuration one way and frames the other would otherwise fill both connections, with each end waiting for the other to read. Each part of a message has 5 s to go out.
- **D8.** The configuration is kept in memory. A source that restarts renders nothing until its controller sends it again.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Limit messages to one Noise message | No fragments | Large scenes and covers couldn't be sent |
| Compress large messages | Often fits | Not always; a second format |
| The engine links to the controller itself | No passing on | Noise in Python, which ADR-0008 rules out |

## Consequences

- The contract gains a message type: source link 1.5. Nodes speak only that version with each other, as no release speaks an older one. The local link stays as it is.
- Frames aren't compressed: `publish` asks for `rgb8` without LZ4, about 13 Mbit/s for the largest canvas. LZ4 can come later without a new decision.
- A controller asks a source for its beat, spectrum and levels only while a client watches them.
