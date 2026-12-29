// Deciding on a device that asks for a key (docs/specs/client-api.md#approval-requests).
// The node decides by id alone, and an id can come back with another request:
// what was picked and what is approved belong to the one request on the screen.

import { ApiError, type Client } from "../api/client";
import type { Scope } from "./access";
import type { KeyRequest } from "./clients";

/** What makes a request this one and no other with its id. */
export const requestKey = ({ id, name, address, expires }: KeyRequest): string =>
  JSON.stringify([id, name, address, expires]);

export const pick = (picks: ReadonlyMap<string, Scope>, request: KeyRequest, scope: Scope): Map<string, Scope> =>
  new Map(picks).set(requestKey(request), scope);

/** The picks of the requests that still wait; the rest are forgotten. */
export function keepPicks(picks: ReadonlyMap<string, Scope>, requests: readonly KeyRequest[]): Map<string, Scope> {
  const waiting = new Set(requests.map(requestKey));
  return new Map([...picks].filter(([key]) => waiting.has(key)));
}

/**
 * Approves `request` with `scope`, or rejects it with `null`, once the node
 * says that it is still the one that waits under its id. An ended one gets the
 * node's own `not_found`.
 */
export async function decide(client: Client, request: KeyRequest, scope: Scope | null): Promise<void> {
  const waiting = await client.get("/auth/requests");
  if (!waiting.some((other) => requestKey(other) === requestKey(request))) {
    throw new ApiError(404, "not_found", "the request has ended");
  }
  const path = { id: request.id };
  if (scope) await client.post("/auth/requests/{id}/approve", { path, body: { scope } });
  else await client.post("/auth/requests/{id}/reject", { path });
}
