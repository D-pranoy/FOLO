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
| [Client API](client-api.md) | Partial (the OpenAPI contract, generated TypeScript types and the conformance harness; the node serves the API, the live channel and the UI's files, with `501` for the endpoints before their run books) |
| [Python client library](client-library.md) | Partial (everything but publishing) |
| [Source link](source-link.md) | Partial (the AsyncAPI contract, message fixtures, the conformance harness, both sides of the local link, and the Noise handshake) |
| [Pairing and connect](pairing-and-connect.md) | Partial (the node's identity and source invites) |
| [Pack format](pack-format.md) | Partial (JSON Schemas for the manifest and the items; the library service reads and applies packs) |
| [Update manifest](update-manifest.md) | Partial (the reader and its checks; nothing writes or downloads it) |
| [Archive install](archive-install.md) | Partial (updating, the launcher and rolling back; no packaging makes the archives) |
| [Effect specifications](effects/README.md) | Partial (the gate test; the six moving modes and the 18 LedFx-inspired scenes are specified, 10 of the scenes are rewritten; the gate is tracked there) |
| [UI parity checklist](ui-parity-checklist.md) | Partial |
| [Visual design](visual-design.md) | Partial (the current studio implements the visual language) |

## Versioning

- Each contract has its own semantic version.
- The node reports the versions it supports in `GET /api/v1/info` and in the source-link handshake.
- A controller accepts sources of the same source-link major version and up to one minor version older.
