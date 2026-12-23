# python-folo

An async, typed Python client for the API of a [FOLO](https://github.com/D-pranoy/FOLO) controller.

```python
import asyncio

import aiohttp

from folo import FoloClient


async def main() -> None:
    async with aiohttp.ClientSession() as session:
        client = FoloClient(session, 'http://127.0.0.1:8777')
        for zone in (await client.get_zones())['zones']:
            print(zone['name'], zone['active'])


asyncio.run(main())
```

- Every operation of the client API is a method, and the answers are plain dicts with types (`folo.models`).
- From another machine, pass a client key: `FoloClient(session, url, key=...)`.
- `async with client.live(['status']) as live:` opens the live channel, and `async for message in live:` gives its messages. After a lost connection (`FoloConnectionError`), open another one and read the state again.
- Failures raise `FoloError`: `FoloConnectionError`, `FoloResponseError`, or `FoloApiError` with the controller's `code` and `details`.

The [specification](https://github.com/D-pranoy/FOLO/blob/HEAD/docs/specs/client-library.md) has the details. `models.py` and `_operations.py` are generated: change `specs/` and run `uv run python scripts/contracts.py generate`.
