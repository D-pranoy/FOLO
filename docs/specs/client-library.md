# Python client library

Status: Draft · Implementation: Partial (everything but publishing; the contract tests run without demo mode)

`python-folo`: an async, typed Python library for the [client API](client-api.md), made for the [Home Assistant](../integrations/home-assistant.md) integration and for scripts. Decided in [ADR-0042](../decisions/ADR-0042-python-client-library.md).

## Package

| Item | Value |
|---|---|
| Distribution, import name | `python-folo`, `folo` |
| Location | `clients/python/` |
| Python | 3.13 or newer |
| Runtime dependency | `aiohttp` |
| Typing | `py.typed`; checked with pyright in strict mode |
| Licence | MIT |

## Client

```python
async with aiohttp.ClientSession() as session:
    client = FoloClient(session, 'http://folo.example:8777', key='folo_c_...')
    zones = await client.get_zones()
    await client.apply_scene('folo/core:default', {'zone': zones['zones'][0]['id']})
```

- **The session** belongs to the caller. The library never closes it.
- **The address** is the controller's `http://` or `https://` address, without a path. Anything else raises `ValueError`.
- **The key** is a [client key](pairing-and-connect.md#client-connect-code). It may be left out on loopback. It goes into the `Authorization` header only, and never into a `repr`, an error message or a log.
- **Redirects** aren't followed: the API has none, and following one could send the key elsewhere. (aiohttp follows them when it opens a WebSocket, but drops the header when one leads to another origin.)

### Methods

One method per operation of `specs/openapi.yaml`, named after its `operationId` in snake case (`getZones` is `get_zones`):
- **Path parameters, then the body,** are positional. Query parameters and `if_match` (a document's revision) are keywords.
- **Path parameters** are given as plain text, and the library percent-encodes them. An empty one, `.` or `..` raises `ValueError`, because it would name another path ([ids in paths](client-api.md#conventions)).
- **The answer** is the JSON as its type, `bytes` for an image or an archive, or `None` for an answer without content.
- **`timeout`**, a keyword of every method, is in seconds. The default is 10. Operations that wait for something have a longer default:

| Operation | Default | Why |
|---|---|---|
| `requestClientKey` | 200 s | Returns when an admin decides, or after 3 minutes |
| `discoverProviders`, `getProviderAdmin`, `postProviderAdmin`, `pairHueBridge` | 60 s | Wait for devices |
| `joinController` | 20 s | Waits up to 10 s for the outcome, or 12 s to become a source |
| `discoverControllers` | 20 s | Searches for 3 s, after a search that is under way |
| `handOverSources` | 25 s | Waits up to 20 s for the sources to move |
| `installPack`, `exportPack`, `getBackup`, `restoreBackup` | 300 s | Large bodies |

### Types

`folo.models` holds a `TypedDict` for every schema the client API and the live channel use ([ADR-0042](../decisions/ADR-0042-python-client-library.md) D3, D4). Unknown fields stay in the `dict`. `create_zone` and `create_provider` also take a `NewZone` or `NewProviderInstance`, where the item's own fields with a default may be left out. A caller that changes a document reads it, changes it and writes the same object back, with `if_match` set to the revision it read.

### Errors

| Exception | Raised when |
|---|---|
| `FoloError` | The base of the others |
| `FoloConnectionError` | The controller can't be reached, the connection is lost, or there's no answer in time |
| `FoloResponseError` | The answer isn't one the client API gives, for example from another server at that address |
| `FoloApiError` | The controller refused: `status`, `code`, `message` and `details`, as in the API's [errors](client-api.md#conventions) |
| `FoloAuthenticationError` | A `FoloApiError` with status 401: the key is missing, wrong or revoked |

An endpoint [before its run book](client-api.md#before-their-run-books) raises `FoloApiError` with the code `not_implemented`.

## Live channel

```python
async with client.live(['status', 'surface:strip']) as live:
    async for message in live:
        ...
```

- **Connecting:** the library opens `/live`, with the key in the request's `Authorization` header, so it needs no `auth` message, and subscribes to the topics given. A refused connection raises `FoloApiError` (for 401 `FoloAuthenticationError`) with the status and an empty `code`: aiohttp doesn't give the body. `subscribe` and `unsubscribe` change them later. More than 64 topics in one call raise `ValueError`.
- **JSON messages** arrive as their `TypedDict`s, told apart by `type`. `subscribed` messages are handled inside and don't arrive.
- **Frames** arrive as objects that name their topic, so a caller never sees a frame index:
  - `SurfaceFrame`: topic, width, height, pixel format, sequence, timestamp and the payload as `bytes`
  - `SignalFrame`: topic, sequence, timestamp and the values
- **Indexes:** a frame belongs to the topic that the latest `subscribed` gave its index. After `unsubscribe`, frames still on their way for that topic are dropped.
- **What it doesn't know:** a JSON message of an unknown `type` and a frame of an unknown kind or format version are skipped, so a newer controller doesn't break an older client. A malformed message or frame raises `FoloResponseError`.
- **The end:** the iteration ends when the caller closes the channel. When the connection is lost or the controller closes it, it raises `FoloConnectionError`.
- **Liveness:** a WebSocket ping every 30 s finds a dead connection.
- **After connecting again,** the caller reads `/state`: the channel doesn't repeat the `config_changed` messages it missed.

## What the Home Assistant entities use

The entities planned in [Home Assistant](../integrations/home-assistant.md#chosen-approach), and what serves each:

| Entity | Client | Ready |
|---|---|---|
| Device per zone | `get_zones`, topic `zone:<id>` | Yes |
| Light: on and off | `activate_zone`, `deactivate_zone` | Yes |
| Light: effect list, effect; scene select | `get_library_items`, `get_show`, `apply_scene` | Yes |
| Numbers and palette select | `get_show` and `put_show` with `if_match` | Yes, as fields of each layer; which layers one number drives is the integration's decision |
| Source select | `get_sources`, `put_zone` | Yes |
| Sync switch | `put_zone` (`hue_sync`) | Yes |
| Screen sync switch | `put_source`, topic `input:<source>` | Yes |
| Sensors | topics `status`, `input:<source>` | Yes |
| Identify button | `identify_target` | Yes |
| Restart button | None: the client API has no restart | No, the API needs an endpoint or the plan drops the button |
| Update | `get_updates` (with `release_url`), `approve_update`, `skip_update` | Yes; its updates come as `event` messages of kind `update` |
| Discovery (zeroconf) | None: Home Assistant browses by itself | Yes, while the controller's remote access and `discovery.enabled` are on |
| Pairing and reauth | `request_client_key` | Yes; an admin approves it in the UI, under System → Devices asking for access |

## Tests

- **Unit tests** run against a fake controller in the test process: requests, encoding, errors, timeouts, the live channel and the frames in `specs/fixtures/`.
- **Contract tests** run against a real node with a home of its own on loopback, without an effect engine, and check that its answers have the fields the types promise. They can move to [demo mode](../process/testing-policy.md#demo-mode), which the node has now.

## Publishing

The release pipeline builds the library from the release's tag, and publishes it when a maintainer approves the `release` environment ([RB-23](../runbooks/m8-release.md#rb-23-release-pipeline)). CI builds the package on every pull request and never publishes it.
