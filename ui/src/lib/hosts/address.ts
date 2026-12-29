// Where the UI may send a browser (docs/architecture/ui.md#clients-and-hosts).
// A pasted code is untrusted: only plain `http://host:port` pages of a machine
// on the local network come out of here, and addresses are read the way the
// browser reads them, so another way to write a number can't slip through.

import { isAddress } from "../codes/link";

/** The four bytes of a dotted IPv4 address. */
function ipv4(host: string): number[] | null {
  const parts = /^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(host);
  return parts ? parts.slice(1).map(Number) : null;
}

function localIpv4([a = 0, b = 0]: number[]): boolean {
  return (
    a === 10 || a === 127 || (a === 172 && b >= 16 && b < 32) || (a === 192 && b === 168) || (a === 169 && b === 254)
  );
}

/** The IPv4 address in an IPv4-mapped IPv6 one, as a URL writes it: `::ffff:c0a8:105`. */
function mapped(host: string): number[] | null {
  const parts = /^::ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/.exec(host);
  if (!parts) return null;
  return parts.slice(1).flatMap((part) => [parseInt(part, 16) >> 8, parseInt(part, 16) & 255]);
}

/** `address` as a URL, or `null` when it isn't `host:port`. */
function urlOf(address: string): URL | null {
  if (!isAddress(address)) return null;
  try {
    return new URL(`http://${address}/`);
  } catch {
    return null;
  }
}

/**
 * The page of the controller at `host:port`, or `null` when no controller
 * would answer there: clients are on the LAN only (ADR-0009 D1), so public IP
 * addresses are refused. A name can't be judged; the user sees it first.
 */
export function originOf(address: string): string | null {
  const url = urlOf(address);
  if (!url) return null;
  const host = url.hostname;
  if (host.startsWith("[")) {
    const inner = host.slice(1, -1);
    const v4 = mapped(inner);
    const local = v4
      ? localIpv4(v4)
      : inner === "::1" || /^f[cd][0-9a-f]{2}:/.test(inner) || /^fe[89ab][0-9a-f]:/.test(inner);
    return local ? url.origin : null;
  }
  const v4 = ipv4(host);
  return !v4 || localIpv4(v4) ? url.origin : null;
}

/**
 * A host as the browser writes it, so that two spellings of one host compare
 * equal: in lower case, IPv6 in its short form and without brackets, and
 * without a trailing dot.
 */
export function hostKey(host: string): string {
  const bare = host.replace(/^\[|\]$/g, "");
  try {
    const url = new URL(`http://${bare.includes(":") ? `[${bare}]` : bare}/`);
    return url.hostname.replace(/^\[|\]$/g, "").replace(/\.$/, "");
  } catch {
    return bare.toLowerCase();
  }
}

/** `host:port` as `hostKey` compares it, or `null` when it isn't an address. */
function addressKey(address: string): string | null {
  const url = urlOf(address);
  return url && `${hostKey(url.hostname)} ${url.port || "80"}`;
}

/** Whether two lists name the same addresses in the same order. */
export const sameAddresses = (a: readonly string[], b: readonly string[]): boolean =>
  a.length === b.length && a.every((address, i) => addressKey(address) === addressKey(b[i] ?? ""));

/** Whether a host name is this computer itself. */
export function isLoopback(hostname: string): boolean {
  const host = hostKey(hostname);
  const v4 = ipv4(host) ?? mapped(host);
  return host === "localhost" || host.endsWith(".localhost") || host === "::1" || v4?.[0] === 127;
}

/** Whether `host:port` is on the computer the browser runs on. */
export function isLoopbackAddress(address: string): boolean {
  const url = urlOf(address);
  return !!url && isLoopback(url.hostname);
}

/** Whether a page at `host` (`location.host`) is at `address`. */
export function isAt(address: string, host: string): boolean {
  const own = addressKey(/:\d+$/.test(host) ? host : `${host}:80`);
  return own !== null && addressKey(address) === own;
}

/**
 * The addresses a page at `hostname` may link to, each once: a code can name
 * one place in two spellings, and the node removes only exact copies. Loopback
 * ones are left out unless the page is on this computer.
 */
export function openable(addresses: readonly string[], hostname: string): string[] {
  const here = isLoopback(hostname);
  const seen = new Set<string>();
  return addresses.filter((address) => {
    const key = addressKey(address);
    if (key === null || seen.has(key) || !originOf(address) || (!here && isLoopbackAddress(address))) return false;
    seen.add(key);
    return true;
  });
}
