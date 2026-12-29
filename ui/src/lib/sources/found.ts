// Looking for controllers to ask (ADR-0058, docs/specs/client-api.md#source-invites-and-joining):
// a source's node searches the network once for each call. What it finds is only
// what somebody there claims, so show the fingerprint beside every name; the
// 6-digit code alone proves a controller (ADR-0045).

import { ApiError, type Client } from "../api/client";
import type { components } from "../api/schema";

/** A found controller as `POST /system/join-request` takes it, with its node id for the fingerprint. */
export interface Found {
  id: string;
  /** Some of the addresses that were claimed for it are left out: asking it may fail. */
  more: boolean;
  /** What to send to ask it, `addresses` too when it is empty: it says that strangers gave them. */
  ask: components["schemas"]["AskController"];
}

export interface Search {
  controllers: Found[];
  /** The search was full, so one may be missing. */
  more: boolean;
}

export async function findControllers(client: Client): Promise<Search> {
  const { controllers, more } = await client.post("/system/controllers/discover");
  const found = controllers.flatMap(({ id, public_key, name, addresses, more: cut }): Found[] => {
    const [address, ...others] = addresses;
    return address ? [{ id, more: cut, ask: { address, addresses: others, public_key, name } }] : [];
  });
  return { controllers: found, more };
}

/** Why a search didn't run, for the person who asked for it. */
export function whyNotFound(cause: unknown): string {
  if (!(cause instanceof ApiError)) return cause instanceof Error ? cause.message : String(cause);
  if (cause.code === "loopback_only") return "Open this page on the computer that is joining.";
  if (cause.code === "discovery_off") return "Finding controllers on the network is turned off on this computer.";
  if (cause.code === "discovery_failed")
    return "This computer can't search the network. Type the address and key instead.";
  return cause.message;
}
