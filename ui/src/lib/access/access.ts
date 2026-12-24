// What this browser may do on the controller (ADR-0044 D3), and signing in
// (docs/architecture/ui.md#signing-in). A key is only ever passed on to
// `POST /auth/login`: nothing here stores one, and no message repeats one.

import { ApiError, type Client } from "../api/client";
import { CodeError, parseCode, type ConnectCode } from "../codes/link";
import { isAt, openable, originOf } from "../hosts/address";
import type { Refusal } from "../stores/session";

/** `control` is everyday use; `admin` is that and the configuration. */
export type Scope = "admin" | "control";

export const SCOPES: readonly (readonly [Scope, string, string])[] = [
  ["control", "Everyday use", "Scenes, brightness and switching zones on and off"],
  ["admin", "Admin", "Everything, with devices, sources, keys and settings"],
];

export const scopeName = (scope: Scope): string => (scope === "admin" ? "Admin" : "Everyday use");

/**
 * The names the node's Host check always takes, and the only ones that spare a
 * browser on its computer the key (ADR-0044 D9). Other names of this computer,
 * such as `folo.localhost`, are loopback too, but the node has to be told them.
 */
export const isOwnName = (hostname: string): boolean =>
  ["localhost", "127.0.0.1", "::1"].includes(hostname.replace(/^\[|\]$/g, "").toLowerCase());

/**
 * Whether the browser needs no key, so that there is no session to end: it is
 * on the node's own computer and uses one of its own names. A name alone isn't
 * enough, because a container's port or a tunnel has a loopback name too.
 */
export async function needsNoKey(client: Client, hostname: string): Promise<boolean> {
  if (!isOwnName(hostname)) return false;
  try {
    // Answers the node's own computer only
    await client.get("/system/status");
    return true;
  } catch {
    return false;
  }
}

/** The pages where a code for another controller can be used, from a page at `hostname`. */
export const pagesElsewhere = (code: ConnectCode | undefined, hostname: string): string[] =>
  openable(code?.addresses ?? [], hostname)
    .map(originOf)
    .filter((origin) => origin !== null);

const ITEMS: Record<Refusal["document"], string> = {
  zones: "Zone",
  show: "Scenes",
  providers: "Device",
  sources: "Source",
};
const FIELDS: Record<string, string> = {
  targets: "lights",
  flash_limiter: "flash limiter",
  hue_sync: "Hue sync",
  rate_hz: "update rate",
};

/** What was refused: "Zone Desk: lights, flash limiter". */
export function refusalText({ document, name, fields }: Refusal): string {
  const parts = fields.map((field) => FIELDS[field] ?? field.replaceAll("_", " "));
  return `${ITEMS[document]} ${name}${parts.length ? `: ${parts.join(", ")}` : ""}`;
}

/** The page waits for its first answer, so not for long. */
const SCOPE_TIMEOUT_MS = 3000;

/**
 * The scope of the browser's session, or `null` when it can't be told. No
 * answer names it, so this reads something that needs `admin`.
 */
export async function readScope(client: Client): Promise<Scope | null> {
  try {
    await client.get("/auth/requests", { timeoutMs: SCOPE_TIMEOUT_MS });
    return "admin";
  } catch (cause) {
    return cause instanceof ApiError && cause.code === "insufficient_scope" ? "control" : null;
  }
}

export interface Entry {
  key?: string;
  /** The code the key is from, when it names other addresses than this page's. */
  elsewhere?: ConnectCode;
  problem?: string;
}

/** Reads what was typed or pasted: a client key, or a connect code that holds one. */
export function readEntry(text: string, host: string): Entry {
  const entry = text.trim();
  if (!entry) return {};
  if (/^folo_c_[A-Za-z0-9_-]{43}$/.test(entry)) return { key: entry };
  if (!/^folo:/i.test(entry)) {
    return { problem: "A key starts with folo_c_ and has 50 characters; a connect code starts with folo://connect." };
  }
  try {
    const code = parseCode(entry);
    if (code.kind === "join") {
      return { problem: "This is an invite for a source. Signing in needs a key or a connect code." };
    }
    const here = code.addresses.some((address) => isAt(address, host));
    return here ? { key: code.key } : { key: code.key, elsewhere: code };
  } catch (cause) {
    return { problem: cause instanceof CodeError ? cause.message : "This code can't be read." };
  }
}

/** The longest the form waits on the node's word; it says 60 s at most. */
const MAX_WAIT_S = 300;

export interface LoginFailure {
  text: string;
  /** Seconds until another try is worth sending. */
  wait: number;
}

export function loginFailure(cause: unknown): LoginFailure {
  if (!(cause instanceof ApiError)) return { text: String(cause), wait: 0 };
  switch (cause.code) {
    case "unauthorized":
      return {
        text: "FOLO doesn't know this key. It may have been revoked, or it belongs to another controller.",
        wait: 0,
      };
    case "too_many_attempts":
      return {
        text: "Too many wrong keys came from this device, so FOLO makes it wait before the next try.",
        wait: Math.min(Math.max(cause.retryAfter ?? 60, 1), MAX_WAIT_S),
      };
    case "network":
      return { text: "FOLO didn't answer. Check that it is running and try again.", wait: 0 };
    default:
      return { text: `FOLO refused to sign you in: ${cause.message}`, wait: 0 };
  }
}
