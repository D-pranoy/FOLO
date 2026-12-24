// What the cards for client devices and remote access work out
// (docs/architecture/ui.md#client-devices-and-remote-access).

import { ApiError } from "../api/client";
import type { components } from "../api/schema";
import { parseCode } from "../codes/link";
import { openable, originOf } from "../hosts/address";

export type ClientInfo = components["schemas"]["ClientInfo"];
export type KeyRequest = components["schemas"]["ClientKeyRequest"];
export type IssuedClient = components["schemas"]["IssuedClient"];
export type SystemInfo = components["schemas"]["SystemSettings"];
export type RemoteAccess = SystemInfo["remote_access"];

export const MAX_NAME = 64;
/** How often the waiting requests are read while their card is in view. */
export const POLL_MS = 5000;
/** How long a request waits for an admin (ADR-0009 D3). */
const REQUEST_S = 180;

/** A name the node takes: something visible, at most 64 characters. */
export const goodName = (name: string): boolean => !!name.trim() && [...name.trim()].length <= MAX_NAME;

/** `last_used` is noted every 10 minutes at most, so no exact time is claimed. */
export function lastUsed(client: ClientInfo, now: number): string {
  if (!client.last_used) return "never used";
  const minutes = Math.floor((now / 1000 - client.last_used) / 60);
  if (minutes < 15) return "used just now";
  if (minutes < 60) return "used within the hour";
  return `last used ${new Date(client.last_used * 1000).toLocaleString()}`;
}

/** When a request runs out. The clocks may differ, so a time that can't be right isn't shown. */
export function timeLeft(expires: number, now: number): string {
  const seconds = expires - now / 1000;
  if (seconds <= 0 || seconds > REQUEST_S) return "runs out within 3 minutes";
  const minutes = Math.ceil(seconds / 60);
  return `runs out in ${minutes === 1 ? "less than a minute" : `about ${minutes} minutes`}`;
}

/** The pages a device's browser can open, from the code it is given. */
export function pagesOf(connectCode: string): string[] {
  try {
    // "": wherever this page is, the device isn't this computer
    const lan = openable(parseCode(connectCode).addresses, "");
    return lan.map(originOf).filter((origin) => origin !== null);
  } catch {
    return [];
  }
}

/** Whether taking `client`'s key away leaves no other device with admin access. */
export const lastAdmin = (clients: readonly ClientInfo[], client: ClientInfo): boolean =>
  client.scope === "admin" && clients.every(({ id, scope }) => id === client.id || scope !== "admin");

export function issueFailure(cause: unknown, name: string): string {
  if (!(cause instanceof ApiError)) return String(cause);
  switch (cause.code) {
    case "network":
      return `FOLO's answer was lost. If ${name} is in the list now, remove it and add it again: its code can't be shown a second time.`;
    case "list_full":
      return "FOLO holds as many devices as it can. Remove one that isn't used any more.";
    case "no_address":
      return "This computer has no name or address that a device could use. Add one under Remote access.";
    default:
      return `Couldn't add ${name}: ${cause.message}`;
  }
}

/** What a decision on a request says when it fails. */
export function decisionFailure(cause: unknown, approving: boolean): string {
  if (approving && cause instanceof ApiError && cause.code === "network") {
    return "FOLO's answer was lost, so the device may have access now. Look for it under Devices with access.";
  }
  if (cause instanceof ApiError && cause.code === "not_found") {
    return "That request has ended: the device stopped waiting, or the time ran out. Ask again from the device.";
  }
  if (cause instanceof ApiError && cause.code === "request_replaced") {
    return "Another request has taken this one's place, so nothing was decided. Compare the id and the address again.";
  }
  if (cause instanceof ApiError && cause.code === "list_full") {
    return "FOLO holds as many devices as it can. Remove one that isn't used any more, then approve again.";
  }
  return `That didn't work: ${cause instanceof Error ? cause.message : String(cause)}`;
}

// ---------------------------------------------------------------- remote access

const SWITCH = "remote_access.enabled";

export const waitsForRestart = (system: SystemInfo): boolean => !!system.restart_required?.includes(SWITCH);

/** Whether other devices can reach FOLO now; `/system` tells what is set, not what runs. */
export const reachable = (system: SystemInfo): boolean => system.remote_access.enabled !== waitsForRestart(system);

export function saveFailure(cause: unknown): string {
  if (!(cause instanceof ApiError)) return String(cause);
  const { setting, by } = cause.details;
  switch (cause.code) {
    case "overridden":
      return `${String(by)} fixes ${setting === SWITCH ? "remote access" : "a host name"} on the computer FOLO runs on, so it can only be changed there.`;
    case "network":
      return "FOLO's answer was lost, so the change may or may not have been made.";
    default:
      return `Nothing was changed: ${cause.message}`;
  }
}
