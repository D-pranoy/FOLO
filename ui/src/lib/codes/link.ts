// The two codes a person pastes or shows as a QR code
// (docs/specs/pairing-and-connect.md): a source invite, `folo://join`, and a
// client connect code, `folo://connect`. Invites are read by the rules of
// `Invite::parse` in crates/folo-pairing, so that the UI and the node agree.
// Both codes are as good as passwords: errors never repeat them.

import { blake2s256 } from "./blake2s";

/** The longest code (`Invite.code` in specs/schema/api.json). */
export const MAX_CODE = 2048;
const MAX_NAME = 64;
const JOIN = "folo://join?";
const CONNECT = "folo://connect?";

export interface Invite {
  kind: "join";
  controllerId: string;
  name: string;
  /** `host:port`, in the order to try them. */
  addresses: string[];
  /** Unix seconds, by the controller's clock, which alone judges it. */
  expires: number;
  /** The code, trimmed: what `POST /system/join` takes. It holds the secret. */
  code: string;
}

export interface ConnectCode {
  kind: "connect";
  controllerId: string;
  name: string;
  addresses: string[];
  /** The client key, sent as a bearer token. */
  key: string;
}

export type Code = Invite | ConnectCode;

export class CodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "CodeError";
  }
}

/** The controller's node id: base32 of the first 10 bytes of BLAKE2s-256. */
export function nodeId(publicKey: Uint8Array): string {
  const alphabet = "abcdefghijklmnopqrstuvwxyz234567";
  let id = "";
  let bits = 0;
  let held = 0;
  for (const byte of blake2s256(publicKey).subarray(0, 10)) {
    held = ((held << 8) | byte) & 0xffff;
    bits += 8;
    while (bits >= 5) {
      bits -= 5;
      id += alphabet[(held >> bits) & 31];
    }
  }
  return id;
}

/** A node id in four groups of four, as people compare it. */
export function fingerprint(id: string): string {
  return id.match(/.{1,4}/g)?.join("-") ?? "";
}

/** Whether `text` is `host:port` and nothing more, so it can go in a URL. */
export function isAddress(text: string): boolean {
  const colon = text.lastIndexOf(":");
  if (colon < 0) return false;
  const host = text.slice(0, colon);
  const port = text.slice(colon + 1);
  if (!/^[0-9]+$/.test(port) || Number(port) < 1 || Number(port) > 65535) return false;
  if (host.startsWith("[") && host.endsWith("]")) {
    if (!/^\[[0-9a-fA-F:.]+\]$/.test(host)) return false;
    try {
      new URL(`http://${host}/`);
      return true;
    } catch {
      return false;
    }
  }
  return /^[A-Za-z0-9._-]{1,253}$/.test(host);
}

/** A field's value, decoded; it must be there exactly once. */
function field(query: string, name: string): string {
  const values = query
    .split("&")
    .filter((pair) => pair.startsWith(`${name}=`))
    .map((pair) => pair.slice(name.length + 1));
  const [value] = values;
  if (value === undefined || values.length > 1) throw missing(name);
  // As the node decodes it: `+` stays, and so does a `%` that starts no escape
  const bytes: number[] = [];
  const raw = new TextEncoder().encode(value);
  for (let i = 0; i < raw.length; i++) {
    const hex = raw[i] === 0x25 ? String.fromCharCode(raw[i + 1] ?? 0, raw[i + 2] ?? 0) : "";
    if (/^[0-9a-fA-F]{2}$/.test(hex)) {
      bytes.push(parseInt(hex, 16));
      i += 2;
    } else bytes.push(raw[i] as number);
  }
  try {
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(new Uint8Array(bytes));
  } catch {
    throw missing(name);
  }
}

const missing = (name: string): CodeError => new CodeError(`The code's field ${name} is missing or malformed.`);

/** A base64url field of exactly `length` bytes, unpadded. */
function decoded(text: string, name: string, length: number): Uint8Array {
  if (!/^[A-Za-z0-9_-]*$/.test(text) || text.length !== Math.ceil((length * 4) / 3)) throw missing(name);
  const bytes = Uint8Array.from(atob(text.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
  // The last character's spare bits must be zero, as the node requires
  if (btoa(String.fromCharCode(...bytes)).replaceAll("=", "") !== text.replaceAll("-", "+").replaceAll("_", "/")) {
    throw missing(name);
  }
  return bytes;
}

function addresses(query: string): string[] {
  const list = field(query, "a").split(",");
  if (!list.every(isAddress)) throw missing("a");
  return list;
}

function controllerName(query: string): string {
  const name = field(query, "n");
  if ([...name].length > MAX_NAME || /\p{Cc}/u.test(name)) throw missing("n");
  return name;
}

function version(query: string): void {
  if (field(query, "v") !== "1") throw new CodeError("The code is for another version of FOLO.");
}

function invite(code: string, query: string): Invite {
  version(query);
  const controllerId = nodeId(decoded(field(query, "pk"), "pk", 32));
  if (field(query, "c") !== controllerId) throw new CodeError("The invite's controller id doesn't fit its key.");
  decoded(field(query, "s"), "s", 16);
  const list = addresses(query);
  const e = field(query, "e");
  const expires = Number(e);
  if (!/^\+?[0-9]+$/.test(e) || !Number.isSafeInteger(expires)) throw missing("e");
  return { kind: "join", controllerId, name: controllerName(query), addresses: list, expires, code };
}

function connect(query: string): ConnectCode {
  version(query);
  const controllerId = field(query, "f");
  if (!/^[a-z2-7]{16}$/.test(controllerId)) throw missing("f");
  const key = field(query, "k");
  if (!key.startsWith("folo_c_")) throw missing("k");
  decoded(key.slice("folo_c_".length), "k", 32);
  return { kind: "connect", controllerId, name: controllerName(query), addresses: addresses(query), key };
}

/** Reads a pasted or scanned code of either kind; unknown fields are ignored. */
export function parseCode(text: string): Code {
  const code = text.trim();
  if (new TextEncoder().encode(code).length <= MAX_CODE) {
    if (code.startsWith(JOIN)) return invite(code, code.slice(JOIN.length));
    if (code.startsWith(CONNECT)) return connect(code.slice(CONNECT.length));
  }
  throw new CodeError("This isn't a FOLO code. It starts with folo://join or folo://connect.");
}
