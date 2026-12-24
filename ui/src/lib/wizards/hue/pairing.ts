// Pairing with a Hue bridge (docs/integrations/hue.md#screens): which bridge, its
// instance, and the link-button request repeated until the node has a result.

import { ApiError, type Client } from "../../api/client";
import type { components } from "../../api/schema";
import type { ProviderInstance } from "../../api/types";
import { newProvider, parseAddress, type Discovered } from "../../devices/providers";

/** How often a pairing under way is asked about. */
export const POLL_MS = 1000;
/** The node answers with its last result this long (10 s), and a little more. */
export const KEPT_MS = 10_500;
/** Requests in a row that may get no answer before the wizard gives up. */
const LOST_AT_MOST = 5;

export interface Bridge {
  id: string;
  name: string;
  address: string;
}

/** What answered at a typed address says of itself: a claim, until a person confirms it. */
export type Claim = components["schemas"]["HueBridge"];

/** Asks an address, or the one of a link that was pasted, which bridge it is. Nothing is stored. */
export function probe(client: Client, typed: string): Promise<Claim> {
  const address = typed
    .trim()
    .replace(/^https?:\/\//i, "")
    .replace(/\/+$/, "");
  return client.post("/providers/hue/probe", { body: { address } });
}

export const hueBridges = (providers: readonly ProviderInstance[]): ProviderInstance[] =>
  providers.filter((p) => p.kind === "hue");

export const bridgesFound = (found: readonly Discovered[]): Bridge[] =>
  found.filter((d) => d.kind === "hue").map(({ id, name, address }) => ({ id, name, address }));

const hostOf = (address: string): string => parseAddress(address).host.toLowerCase();

/** The instance a bridge already has: by its id, else one at its address that was added without an id. */
export function instanceOf(providers: readonly ProviderInstance[], bridge: Bridge): ProviderInstance | undefined {
  const id = bridge.id.toLowerCase();
  const known = (match: (bridgeId: string, address: string) => boolean): ProviderInstance | undefined =>
    hueBridges(providers).find(({ settings: s }) => s.kind === "hue" && match(s.bridge_id.toLowerCase(), s.address));
  return (
    known((bridgeId) => bridgeId === id) ??
    known((bridgeId, address) => !bridgeId && hostOf(address) === hostOf(bridge.address))
  );
}

/** A bridge's instance, and the address to pair it at when that isn't the one FOLO has. */
export interface Used {
  id: string;
  address: string;
}

/**
 * The bridge's instance, added when there is none. A known one keeps its address: what answers at
 * another is only a claim until pairing there has succeeded, and the node stores it then.
 */
export async function useBridge(client: Client, providers: readonly ProviderInstance[], bridge: Bridge): Promise<Used> {
  const known = instanceOf(providers, bridge);
  if (!known) {
    const made = await client.post("/providers", {
      body: newProvider("hue", bridge.name, bridge.address, bridge.id),
    });
    return { id: (made as ProviderInstance).id, address: "" };
  }
  const { settings } = known;
  if (settings.kind !== "hue") return { id: known.id, address: "" };
  if (!settings.bridge_id) {
    // It never worked without the id, so nothing is lost
    const whole = { ...known, settings: { ...settings, address: bridge.address, bridge_id: bridge.id } };
    await client.put("/providers/{id}", { path: { id: known.id }, body: whole });
    return { id: known.id, address: "" };
  }
  return { id: known.id, address: settings.address === bridge.address ? "" : bridge.address };
}

/** In fours, so that it can be compared by eye. */
export const grouped = (fingerprint: string): string => fingerprint.match(/.{1,4}/g)?.join(" ") ?? "";

export interface PairingState {
  phase: "idle" | "asking" | "button" | "certificate" | "paired" | "timeout" | "failed";
  /** The node's words, for `failed`; why nothing happens yet, for `asking`. */
  message: string;
  /** For `button`: the seconds left, when the node says. */
  seconds: number | null;
  /** For `certificate`: what to confirm. */
  fingerprint: string;
  /** For `certificate`: FOLO trusted this bridge with another one before. */
  changed: boolean;
}

export const IDLE: PairingState = { phase: "idle", message: "", seconds: null, fingerprint: "", changed: false };

export interface Clock {
  now(): number;
  sleep(ms: number): Promise<void>;
}

export const CLOCK: Clock = {
  now: () => performance.now(),
  sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
};

/** The end of a fingerprint a person types to say that they compared it. */
export const PROOF = 4;
export const proves = (typed: string, fingerprint: string): boolean =>
  fingerprint.length > PROOF && typed.trim().toLowerCase() === fingerprint.slice(-PROOF).toLowerCase();

/** Until when the node holds an instance's result, for every wizard of this page. */
const results = new WeakMap<Client, Map<string, number>>();

export function createPairing(client: Client, emit: (state: PairingState) => void, clock: Clock = CLOCK) {
  /** Each start, so that one that was left changes nothing. */
  let run = 0;
  const kept = results.get(client) ?? new Map<string, number>();
  results.set(client, kept);

  /** `address` goes with each request, so that all are about the same pairing. */
  const ask = (id: string, address: string, certificate?: string) =>
    client.post("/providers/{id}/hue/pair", {
      path: { id },
      body: { ...(address ? { address } : {}), ...(certificate ? { certificate_sha256: certificate } : {}) },
    });

  async function follow(id: string, address: string, certificate?: string): Promise<void> {
    const mine = ++run;
    const tell = (change: Partial<PairingState>): void => emit({ ...IDLE, ...change });
    // Until then the node would answer with the last result. A confirmed certificate asks afresh
    const wait = certificate ? 0 : (kept.get(id) ?? -Infinity) - clock.now();
    tell({ phase: "asking", message: wait > 0 ? "The bridge can be asked again in a few seconds." : "" });
    if (wait > 0) await clock.sleep(wait);

    let confirm = certificate;
    let lost = 0;
    /** The confirmation got no answer: it may have arrived, or not. */
    let unsure = false;
    while (mine === run) {
      let answer: components["schemas"]["HuePairing"];
      try {
        const got = await ask(id, address, confirm);
        if (mine !== run) return;
        answer = got;
        lost = 0;
        // Only once: with it, a request after the result would start a new pairing
        confirm = undefined;
      } catch (cause) {
        if (mine !== run) return;
        const unanswered = cause instanceof ApiError && cause.status === 0;
        if (confirm) {
          unsure = true;
          confirm = undefined;
        }
        if (unanswered && ++lost < LOST_AT_MOST) {
          await clock.sleep(POLL_MS);
          continue;
        }
        return tell({ phase: "failed", message: cause instanceof Error ? cause.message : String(cause) });
      }
      const { state, message } = answer;
      if (state !== "waiting") {
        kept.set(id, clock.now() + KEPT_MS);
        if (state === "paired" || state === "timeout") return tell({ phase: state });
        const fingerprint = answer.certificate_sha256;
        if (fingerprint && fingerprint === certificate && unsure) {
          // Still the question from before: the confirmation never arrived
          confirm = certificate;
          unsure = false;
          continue;
        }
        // Asked again for the one just confirmed, it is a failure and not a question
        if (fingerprint && fingerprint !== certificate) {
          return tell({ phase: "certificate", fingerprint, changed: answer.certificate_changed === true });
        }
        return tell({ phase: "failed", message });
      }
      const seconds = answer.seconds_left;
      tell(seconds === undefined ? { phase: "asking" } : { phase: "button", seconds });
      await clock.sleep(POLL_MS);
    }
  }

  return {
    /** `address` is where to pair, when that isn't where FOLO has the bridge. */
    start: (id: string, address = ""): Promise<void> => follow(id, address),
    /** The person said the certificate is their bridge's. */
    confirm: (id: string, fingerprint: string, address = ""): Promise<void> => follow(id, address, fingerprint),
    /** Stops asking; the node ends its pairing by itself. */
    stop(): void {
      run++;
    },
  };
}
