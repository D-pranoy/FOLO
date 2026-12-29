// The other controllers this browser knows
// (docs/architecture/ui.md#hosts-in-a-browser). An entry never holds a key: the
// other controller's own page asks for it (provisional: ADR-0009 lets clients
// store keys, and a page's storage is open to every script in it). Codes and the
// stored list are both untrusted, and go through the same checks.

import type { ConnectCode } from "../codes/link";
import { isLoopbackAddress, openable, sameAddresses } from "./address";

export interface Host {
  /** The controller's node id. */
  id: string;
  name: string;
  /** `host:port`, in the order to try them. */
  addresses: string[];
  /** The address opened last, tried first the next time. */
  last?: string;
}

/** A link that was followed, to offer the next address on coming back. */
export interface Attempt {
  id: string;
  address: string;
}

type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const LIST_KEY = "folo.hosts";
const ATTEMPT_KEY = "folo.hostAttempt";
export const MAX_HOSTS = 32;
const MAX_ADDRESSES = 16;
const MAX_NAME = 64;

const usable = (addresses: readonly string[], hostname: string): string[] =>
  openable(addresses, hostname).slice(0, MAX_ADDRESSES);

/** An entry as stored, or `null` when it isn't one. */
function entry(value: unknown, hostname: string): Host | null {
  if (!value || typeof value !== "object") return null;
  const { id, name, addresses, last } = value as Record<string, unknown>;
  if (typeof id !== "string" || !/^[a-z2-7]{16}$/.test(id)) return null;
  if (typeof name !== "string" || !Array.isArray(addresses)) return null;
  const list = usable(
    addresses.filter((address) => typeof address === "string"),
    hostname,
  );
  if (!list.length) return null;
  const host: Host = { id, name: [...name].slice(0, MAX_NAME).join(""), addresses: list };
  if (typeof last === "string" && list.includes(last)) host.last = last;
  return host;
}

function read(storage: () => Store, key: string): unknown {
  try {
    return JSON.parse(storage().getItem(key) ?? "null");
  } catch {
    return null; // blocked, or not ours
  }
}

/** `false` when the browser keeps nothing. */
function write(storage: () => Store, key: string, value: unknown): boolean {
  try {
    if (value === null) storage().removeItem(key);
    else storage().setItem(key, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}

// Reading the property is what throws when storage is blocked
const local = (): Store => localStorage;
const tab = (): Store => sessionStorage;

export function loadHosts(hostname: string, storage = local): Host[] {
  const saved = read(storage, LIST_KEY);
  if (!Array.isArray(saved)) return [];
  const hosts: Host[] = [];
  for (const value of saved) {
    const host = entry(value, hostname);
    if (host && !hosts.some(({ id }) => id === host.id)) hosts.push(host);
  }
  return hosts.slice(0, MAX_HOSTS);
}

export const saveHosts = (hosts: readonly Host[], storage = local): boolean => write(storage, LIST_KEY, hosts);

/** A code that would send a known controller's link somewhere else. */
export interface Change {
  old: Host;
  next: Host;
}

export interface Added {
  hosts?: Host[];
  problem?: string;
  /** To be asked about first: nothing in a code proves whose it is. */
  change?: Change;
}

/** The list with a code's controller. Another entry's addresses only ever change through `replaceHost`. */
export function addHost(hosts: readonly Host[], code: ConnectCode, hostname: string, own: string | undefined): Added {
  if (code.controllerId === own) return { problem: "That is the controller this page is from." };
  const addresses = usable(code.addresses, hostname);
  if (!addresses.length) {
    return {
      problem: code.addresses.every(isLoopbackAddress)
        ? "This code works only on the computer it was made on. Turn on remote access there and make a new one."
        : "None of the code's addresses is on a local network, so this page won't open them.",
    };
  }
  const host: Host = { id: code.controllerId, name: code.name, addresses };
  const old = hosts.find(({ id }) => id === host.id);
  if (old) return sameAddresses(old.addresses, addresses) ? { hosts: [...hosts] } : { change: { old, next: host } };
  if (hosts.length >= MAX_HOSTS) return { problem: `This browser keeps ${MAX_HOSTS} controllers. Remove one first.` };
  return { hosts: [...hosts, host] };
}

/**
 * The list after a yes to `change`, or what to ask instead when the entry isn't
 * the one that was shown any more: another tab may have changed it.
 */
export function replaceHost(hosts: readonly Host[], { old, next }: Change): Added {
  const now = hosts.find(({ id }) => id === next.id);
  if (!now) return { hosts: [...hosts, next] };
  if (!sameAddresses(now.addresses, old.addresses)) return { change: { old: now, next } };
  return { hosts: hosts.map((host) => (host === now ? next : host)) };
}

/** The addresses of a change that the entry didn't have. */
export const newAddresses = ({ old, next }: Change): string[] =>
  next.addresses.filter((address) => !old.addresses.some((known) => sameAddresses([known], [address])));

/** The address to open first. */
export const firstAddress = (host: Host): string => host.last ?? (host.addresses[0] as string);

/** The one to try after `address`, round the list, or `null` when there is no other. */
export function nextAddress(host: Host, address: string): string | null {
  if (host.addresses.length < 2) return null;
  return host.addresses[(host.addresses.indexOf(address) + 1) % host.addresses.length] ?? null;
}

export const opened = (hosts: readonly Host[], attempt: Attempt): Host[] =>
  hosts.map((host) => (host.id === attempt.id ? { ...host, last: attempt.address } : host));

/** Remembers a followed link in this tab only. */
export const noteAttempt = (attempt: Attempt | null, storage = tab): boolean => write(storage, ATTEMPT_KEY, attempt);

/** The link this tab came back from, when it is still one of a known host's. */
export function lastAttempt(hosts: readonly Host[], storage = tab): Attempt | null {
  const saved = read(storage, ATTEMPT_KEY) as Partial<Attempt> | null;
  const host = hosts.find(({ id }) => id === saved?.id);
  return host && saved?.address && host.addresses.includes(saved.address)
    ? { id: host.id, address: saved.address }
    : null;
}
