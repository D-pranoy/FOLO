# ADR-0042: The Python client library

Status: Accepted
Date: 2026-12-23

## Context

[ADR-0022](ADR-0022-home-assistant-integration-strategy.md) D1 asks for an async Python client library, published to PyPI from CI, that a Home Assistant integration can use. It leaves open where the library lives, what its types are and how much of it is generated.

- Home Assistant wants a device's protocol code in a library on PyPI that accepts a shared `aiohttp` session ([API library rules](https://developers.home-assistant.io/docs/api_lib_index/)). It pins its own versions of shared dependencies, so every dependency of the library is a version it may not agree with.
- The library is newer or older than the controllers it talks to. The contract's schemas refuse unknown fields (`additionalProperties: false`), and so do the pydantic models generated from them for the effect engine.
- Documents are written whole (`PUT /show`, `PUT /zones/{id}`). A client that drops the fields it doesn't know deletes them for everyone.
- Shared types are generated, never copied by hand ([ADR-0004](ADR-0004-implementation-languages-and-contracts.md)).

## Decision

- **D1.** The library is the distribution **`python-folo`**, imported as **`folo`**. It lives in `clients/python/` in this repository, as a member of the uv workspace, so a contract change and the library change land together.
- **D2.** It needs Python 3.13 or newer, and **`aiohttp` is its only runtime dependency**. It shares no code with `folo-source`.
- **D3.** Models are **`TypedDict`s generated from the JSON Schemas**. The JSON stays a plain `dict`: nothing is validated or converted, and unknown fields survive a read, a change and a write.
- **D4.** In the generated types, a field with a default is always present, as in the UI's types: the node answers with complete documents. In a type that is only ever sent, it may be left out.
- **D5.** There is **one generated method per OpenAPI operation**, named after its `operationId` in snake case. Operations tagged `websockets` have none. The transport, the errors, the live channel and the frame decoding are written by hand.
- **D6.** `scripts/contracts.py generate` writes the generated files and `check` fails on drift, as for the other languages.
- **D7.** The library makes no decisions for its caller: no automatic retries, no reconnecting, no cached state. It reports a lost connection, and the caller connects again and reads the state.
- **D8.** Its version is the FOLO release it comes from, taken from the git tag ([ADR-0019](ADR-0019-ci-cd-versioning-and-releases.md) D2). The release pipeline publishes it with PyPI trusted publishing, without a stored token.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| pydantic models, as the engine has | Validation; attribute access | A dependency Home Assistant pins; the generated models refuse the fields of a newer controller; ignoring them instead loses them on a write |
| Generated dataclasses | Attribute access, no dependency | Conversion code both ways; unknown fields need a side channel |
| A generator such as openapi-python-client | Nothing to maintain | Its own runtime and HTTP client instead of an injected `aiohttp` session; no live channel |
| A repository of its own | Its own releases | Contract and library changes land apart, and drift can't be checked in one pull request |

## Consequences

- A pull request that changes `specs/` also regenerates the library.
- Values aren't checked at run time: a type checker finds a wrong field, and the controller refuses a wrong request.
- The name `python-folo` was free on PyPI when this was decided, and is only secured by the first publish. The repository owner sets up the trusted publisher ([governance](../process/governance.md)).
- The details are in the [client library specification](../specs/client-library.md).
