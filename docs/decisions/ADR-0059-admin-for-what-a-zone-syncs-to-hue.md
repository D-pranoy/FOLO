# ADR-0059: Changing what a zone syncs to a Hue bridge needs admin

Status: Proposed
Date: 2026-12-25

> The lead maintainer has not accepted this decision. It is built provisionally with the recommended answer.

## Context

[ADR-0044](ADR-0044-client-access-in-detail.md) D3 lets a `control` key send `PUT /zones/{id}` while it leaves the zone's `targets`, `hue_sync` and `flash_limiter` as they are. The first two choose devices, and the third protects people. The rest of a zone counted as everyday use, because it stayed in FOLO.

[Zone sync](../integrations/hue.md#zone-sync) ([ADR-0013](ADR-0013-hue-provider-and-zone-sync.md) D7) changed that. While a zone's `hue_sync.mode` is `export` or `two_way`, the node sends the zone's parts that sync to the Hue bridge by itself, within a second of an edit:

- `name` becomes the name of the entertainment area.
- `type` becomes its type.
- `bounds` scales the positions of its lights.

So a `control` key can rename an area on the bridge, change its type and move its lights, though ADR-0044 keeps devices for `admin`. It can't add lights, choose another area or turn sync on.

## Decision

This narrows ADR-0044 D3. Its other decisions stand.

- **D1.** **`PUT /zones/{id}` needs `admin` to change a zone's `name`, `type` or `bounds` while the zone's `hue_sync.mode` is `export` or `two_way`.** Without it the request gets `403 insufficient_scope`, with a message that names the field, and changes nothing.
- **D2.** **The stored mode decides,** not the one in the request. A request that changes the mode needs `admin` already.
- **D3.** **`off` and `import` ask for nothing more.** Nothing is written to the bridge then.
- **D4.** **A body that leaves one of these fields out sets its default,** which is a change like any other, so the same rule holds.
- **D5.** Everything else that D3 of ADR-0044 gives `control` stays, in every mode: the ambient light, brightness, scenes, activation and test patterns.
- **D6.** **Values set before sync is turned on go to the bridge with it.** A `control` key may have edited them while the mode was `off` or `import`. Turning on `export` or `two_way` is the admin's decision about the zone as it is then, so the interface should show its name, type and size at that point.
- **D7.** A mode that the node doesn't know counts as one that writes to the bridge, so a mode added later starts out closed.

## Alternatives considered

| Option | Pros | Cons |
|---|---|---|
| Document it as intended | Nothing to build | `control` changes a device, which every other rule of ADR-0044 keeps for `admin` |
| Take the edit, and don't sync it | A `control` key can still rename the zone | The zone and its area differ until an admin does something, and in `two_way` the difference looks like a conflict |
| `admin` for these fields in every zone | One rule, whatever the mode | Takes renaming a zone from `control` where it reaches no device |
| A scope of its own for device changes | Precise | A third scope to explain and to give out, for one case |

## Consequences

- Someone with a `control` key can't rename a zone that is synced to Hue, and the interface shows the node's refusal as a save that failed. An interface that knows its scope could lock the three fields; it doesn't yet.
- A `control` client that saves a whole zone with an old name, after the area was renamed on the bridge, is refused even for an everyday edit. Reading the zone again helps, and undoing the rename would be worse.
- Turning on `export` or `two_way` closes the three fields for `control` keys, and turning sync off opens them again.
- Documents that change: [client API](../specs/client-api.md#scopes) and [Hue](../integrations/hue.md#zone-sync).
- To verify: each of the three fields in each of the four modes, with a `control` key, an `admin` key and on the node's machine; that a refused request changes nothing; and that everyday edits of a synced zone still work.
