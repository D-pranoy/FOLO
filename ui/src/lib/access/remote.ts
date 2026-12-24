// Changing remote access (docs/architecture/ui.md#client-devices-and-remote-access).
// The node takes the whole setting, so a change is kept apart from what it was
// made on. It is sent with that one's revision; when somebody was faster the
// node refuses, and the change is put on top of the newest setting.

import { ApiError, type Client } from "../api/client";
import { isAddress } from "../codes/link";
import { hostKey } from "../hosts/address";
import { isOwnName } from "./access";
import type { RemoteAccess, SystemInfo } from "./clients";

/** What the person changed; `null` where they changed nothing. */
export interface Draft {
  enabled: boolean | null;
  /** The host names as typed. */
  hosts: string | null;
}

export const NO_DRAFT: Draft = { enabled: null, hosts: null };

export interface Hosts {
  hosts: string[];
  /** The entries that aren't a name or an address. */
  bad: string[];
}

/** Reads the host names as typed: one a line, or with commas or spaces. */
export function readHosts(text: string): Hosts {
  const hosts: string[] = [];
  const bad: string[] = [];
  for (const typed of text.split(/[\s,]+/).filter(Boolean)) {
    // The node takes an IPv6 address without its brackets
    const host = typed.replace(/^\[(.*)\]$/, "$1");
    const good = isAddress(host.includes(":") ? `[${host}]:1` : `${host}:1`);
    const list = good ? hosts : bad;
    if (!list.includes(good ? host : typed)) list.push(good ? host : typed);
  }
  return { hosts, bad };
}

const has = (hosts: readonly string[], host: string): boolean => hosts.some((h) => hostKey(h) === hostKey(host));

const sameHosts = (a: readonly string[], b: readonly string[]): boolean =>
  a.length === b.length && a.every((host, i) => host === b[i]);

const same = (a: RemoteAccess, b: RemoteAccess): boolean =>
  a.enabled === b.enabled && sameHosts(a.allowed_hosts, b.allowed_hosts);

/** The setting with the person's change on it. */
export function withDraft(base: RemoteAccess, draft: Draft): RemoteAccess {
  return {
    enabled: draft.enabled ?? base.enabled,
    allowed_hosts: draft.hosts === null ? base.allowed_hosts : readHosts(draft.hosts).hosts,
  };
}

export const changes = (base: RemoteAccess, draft: Draft): boolean => !same(base, withDraft(base, draft));

/** The same change, made on a newer setting: what the person left alone follows it. */
export function rebase(base: RemoteAccess, latest: RemoteAccess, draft: Draft): Draft {
  const wanted = withDraft(base, draft);
  const enabled = wanted.enabled === base.enabled ? null : wanted.enabled;
  if (sameHosts(wanted.allowed_hosts, base.allowed_hosts)) return { enabled, hosts: null };
  const typed = wanted.allowed_hosts;
  const old = base.allowed_hosts;
  const kept = latest.allowed_hosts.filter((host) => has(typed, host) || !has(old, host));
  const added = typed.filter((host) => !has(old, host) && !has(latest.allowed_hosts, host));
  return { enabled, hosts: [...kept, ...added].join("\n") };
}

/** What somebody else changed, in sentences. */
export function difference(base: RemoteAccess, latest: RemoteAccess): string[] {
  const told: string[] = [];
  if (base.enabled !== latest.enabled) told.push(`Remote access was turned ${latest.enabled ? "on" : "off"}.`);
  const added = latest.allowed_hosts.filter((host) => !base.allowed_hosts.includes(host));
  const removed = base.allowed_hosts.filter((host) => !latest.allowed_hosts.includes(host));
  if (added.length) told.push(`Added: ${added.join(", ")}.`);
  if (removed.length) told.push(`Taken away: ${removed.join(", ")}.`);
  if (!told.length && !same(base, latest)) told.push("The names are in another order.");
  return told;
}

export interface Page {
  hostname: string;
  /** Whether this browser needs no key (`needsNoKey`). */
  local: boolean;
}

/** Whether a change could shut out the page that makes it, which then can't take it back. */
export function cutsOff(before: RemoteAccess, after: RemoteAccess, page: Page): boolean {
  if (before.enabled && !after.enabled && !page.local) return true;
  // Any other name works only while it is listed, `folo.localhost` too
  return (
    !isOwnName(page.hostname) && has(before.allowed_hosts, page.hostname) && !has(after.allowed_hosts, page.hostname)
  );
}

/** `saved`: the settings now. `moved`: somebody else changed them first, and nothing was saved. */
export type Applied = { saved: SystemInfo } | { moved: SystemInfo };

/** Saves the draft, unless the setting isn't `base`'s any more. */
export async function applyDraft(client: Client, base: SystemInfo, draft: Draft): Promise<Applied> {
  const { start_at_sign_in, service, revision } = base;
  const body = { remote_access: withDraft(base.remote_access, draft), start_at_sign_in, service };
  try {
    return { saved: await client.put("/system", { body, ...(revision === undefined ? {} : { ifMatch: revision }) }) };
  } catch (cause) {
    if (!(cause instanceof ApiError && cause.code === "revision_mismatch")) throw cause;
    return { moved: await client.get("/system") };
  }
}
