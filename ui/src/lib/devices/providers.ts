// Provider instances and discovery.

import type { Client } from "../api/client";
import type { LiveStatus, ProviderInstance } from "../api/types";

export type Kind = ProviderInstance["kind"];
export type Discovered = Awaited<ReturnType<typeof discover>>[number];

export const KIND_NAMES: Record<Kind, string> = { hyperion: "Hyperion", wled: "WLED", hue: "Hue bridge" };

/** Searches the network, for every kind of device unless `kinds` names some. */
export const discover = (client: Client, kinds?: readonly Kind[]) =>
  client.post("/providers/discover", { body: kinds ? { kinds: [...kinds] } : {}, timeoutMs: 0 });

export interface Address {
  host: string;
  port?: number;
}

/** `host`, `host:port`, `[v6]`, `[v6]:port` or a bare IPv6 address. */
export function parseAddress(address: string): Address {
  const trimmed = address.trim();
  const bracketed = /^\[([^\]]*)\](?::(\d+))?$/.exec(trimmed);
  const plain = /^([^:]*):(\d+)$/.exec(trimmed);
  const found = bracketed ?? plain;
  if (!found) return { host: trimmed };
  const port = Number(found[2]);
  return found[2] && port >= 1 && port <= 65535 ? { host: found[1] ?? "", port } : { host: found[1] ?? "" };
}

/** The body of `POST /providers`; the node fills in the rest. */
export function newProvider(kind: Kind, name: string, address: string, bridgeId = "") {
  const { host, port } = parseAddress(address);
  const settings =
    kind === "hyperion"
      ? { kind, host, ...(port ? { port } : {}) }
      : kind === "wled"
        ? { kind, host: address.trim() }
        : { kind, address: address.trim(), bridge_id: bridgeId };
  return { kind, name: (name.trim() || KIND_NAMES[kind]).slice(0, 64), settings } as Partial<ProviderInstance>;
}

export const addressOf = (provider: ProviderInstance): string => {
  const settings = provider.settings;
  return settings.kind === "hue" ? settings.address : settings.host;
};

/** Whether a discovered device already has an instance: by bridge id, else by host. */
export function isAdded(providers: readonly ProviderInstance[], found: Discovered): boolean {
  const host = parseAddress(found.address).host.toLowerCase();
  return providers.some((provider) => {
    if (provider.kind !== found.kind) return false;
    const settings = provider.settings;
    if (settings.kind === "hue" && settings.bridge_id)
      return settings.bridge_id.toLowerCase() === found.id.toLowerCase();
    return parseAddress(addressOf(provider)).host.toLowerCase() === host;
  });
}

export function stateOf(
  provider: ProviderInstance,
  status: LiveStatus | null,
): { label: string; pill: "ok" | "warn" | "err" | "off" } {
  if (!provider.enabled) return { label: "Off", pill: "off" };
  const live = status?.providers[provider.id];
  if (!live) return { label: "No status", pill: "off" };
  if (live.state === "connected") return { label: "Connected", pill: "ok" };
  if (live.state === "error") return { label: live.message || "Error", pill: "err" };
  if (live.state === "disconnected") return { label: "Disconnected", pill: "warn" };
  return { label: "Off", pill: "off" };
}
