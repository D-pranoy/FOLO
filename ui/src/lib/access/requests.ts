// Deciding on a device that asks for a key (docs/specs/client-api.md#approval-requests).
// An id can come back with another request, so what was picked and what is
// approved belong to the one request on the screen, which its instance names.

import type { Client } from "../api/client";
import type { Scope } from "./access";
import type { KeyRequest } from "./clients";

/** What makes a request this one and no other with its id. */
export const requestKey = ({ id, name, address, expires, instance }: KeyRequest): string =>
  JSON.stringify([id, name, address, expires, instance]);

export const pick = (picks: ReadonlyMap<string, Scope>, request: KeyRequest, scope: Scope): Map<string, Scope> =>
  new Map(picks).set(requestKey(request), scope);

/** The picks of the requests that still wait; the rest are forgotten. */
export function keepPicks(picks: ReadonlyMap<string, Scope>, requests: readonly KeyRequest[]): Map<string, Scope> {
  const waiting = new Set(requests.map(requestKey));
  return new Map([...picks].filter(([key]) => waiting.has(key)));
}

/**
 * Approves `request` with `scope`, or rejects it with `null`. The node refuses
 * with `request_replaced` when another one waits under its id by now.
 */
export async function decide(client: Client, request: KeyRequest, scope: Scope | null): Promise<void> {
  const path = { id: request.id };
  const seen = request.instance === undefined ? {} : { instance: request.instance };
  if (scope) await client.post("/auth/requests/{id}/approve", { path, body: { scope, ...seen } });
  else await client.post("/auth/requests/{id}/reject", { path, body: seen });
}
