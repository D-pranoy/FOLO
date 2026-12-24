# Specifications

Status: Accepted

Specifications define contracts between components. They are the second-highest authority after the [decisions](../decisions/README.md).

## Prose and machine-readable forms

These documents are the human-readable specifications. Run book RB-02 turns them into machine-readable contracts in the repository's `specs/` directory:

| Contract | Machine-readable form | Generated code |
|---|---|---|
| Configuration and API models | JSON Schema (`specs/schema/*.json`) | Python (pydantic), Rust (serde, via typify), TypeScript |
| Client API | OpenAPI 3.1 (`specs/openapi.yaml`) | TypeScript client types; the Python client library; server conformance tests |
| WebSocket channels (live data, source link, ingest) | AsyncAPI 3.0 (`specs/asyncapi.yaml`) | Message types; conformance tests |

Once a machine-readable form exists, it and this prose must agree. A change to either goes through the [workflow](../process/workflow.md), together with an ADR when the change breaks compatibility.

## Index

| Specification | Implementation |
|---|---|
| [Configuration model](config-model.md) | Partial (JSON Schemas, generated types, clampers and the v1 migration; the node reads and writes the documents) |
| [Client API](client-api.md) | Partial (everything but updates and ingest, which answer `501`) |
| [Python client library](client-library.md) | Partial (everything but publishing) |
| [Source link](source-link.md) | Partial (the local and capture links, the Noise handshake with its three purposes, and the messages between nodes; no pack, pairing, update or log methods and no ingest) |
| [Pairing and connect](pairing-and-connect.md) | Partial (everything in the node but finding controllers; the UI for source invites only) |
| [Pack format](pack-format.md) | Complete |
| [Update manifest](update-manifest.md) | Partial (the reader and its checks; nothing writes or downloads it) |
| [Effect specifications](effects/README.md) | Partial (the gate test; the six moving modes and the 18 LedFx-inspired scenes are specified, 10 of the scenes are rewritten; the gate is tracked there) |
| [UI parity checklist](ui-parity-checklist.md) | Partial |
| [Visual design](visual-design.md) | Partial (the current studio implements the visual language; the new UI follows this specification) |

## Versioning

- Each contract has its own semantic version.
- The node reports the versions it supports in `GET /api/v1/info` and in the source-link handshake.
- A controller accepts sources of the same source-link major version and up to one minor version older.
