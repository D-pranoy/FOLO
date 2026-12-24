// Pairing with a Hue bridge (docs/integrations/hue.md#screens): which bridge, its
// instance, and the link-button request repeated until the node has a result.

import { ApiError, type Client } from "../../api/client";
import type { components } from "../../api/schema";
import type { ProviderInstance } from "../../api/types";
import { newProvider, type Discovered } from "../../devices/providers";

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

/** Asks an address which bridge it is. Nothing is stored. */
export const probe = (client: Client, address: string): Promise<Claim> =>
  client.post("/providers/hue/probe", { body: { address: address.trim() } });

export const hueBridges = (providers: readonly ProviderInstance[]): ProviderInstance[] =>
  providers.filter((p) => p.kind === "hue");

export const bridgesFound = (found: readonly Discovered[]): Bridge[] =>
  found.filter((d) => d.kind === "hue").map(({ id, name, address }) => ({ id, name, address }));

/** The instance a bridge already has. */
export function instanceOf(providers: readonly ProviderInstance[], bridge: Bridge): ProviderInstance | undefined {
  const id = bridge.id.toLowerCase();
  return hueBridges(providers).find(
    ({ settings }) => settings.kind === "hue" && settings.bridge_id.toLowerCase() === id,
  );
}

/** The bridge's instance, added when there is none and moved to the address it was just found at. */
export async function useBridge(
  client: Client,
  providers: readonly ProviderInstance[],
  bridge: Bridge,
): Promise<string> {
  const known = instanceOf(providers, bridge);
  if (!known) {
    const made = await client.post("/providers", {
      body: newProvider("hue", bridge.name, bridge.address, bridge.id),
    });
    return (made as ProviderInstance).id;
  }
  if (known.settings.kind === "hue" && known.settings.address !== bridge.address) {
    const moved = { ...known, settings: { ...known.settings, address: bridge.address } };
    await client.put("/providers/{id}", { path: { id: known.id }, body: moved });
  }
  return known.id;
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
}

export const IDLE: PairingState = { phase: "idle", message: "", seconds: null, fingerprint: "" };

export interface Clock {
  now(): number;
  sleep(ms: number): Promise<void>;
}

export const CLOCK: Clock = {
  now: () => performance.now(),
  sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
};

export function createPairing(client: Client, emit: (state: PairingState) => void, clock: Clock = CLOCK) {
  /** Each start, so that one that was left changes nothing. */
  let run = 0;
  /** The instance whose result the node still holds, and until when. */
  let kept = { id: "", until: 0 };

  const ask = (id: string, certificate?: string) =>
    client.post("/providers/{id}/hue/pair", {
      path: { id },
      body: certificate ? { certificate_sha256: certificate } : {},
    });

  async function follow(id: string, certificate?: string): Promise<void> {
    const mine = ++run;
    const tell = (change: Partial<PairingState>): void => emit({ ...IDLE, ...change });
    // Until then the node would answer with the last result. A confirmed certificate asks afresh
    const wait = kept.id === id && !certificate ? kept.until - clock.now() : 0;
    tell({ phase: "asking", message: wait > 0 ? "The bridge can be asked again in a few seconds." : "" });
    if (wait > 0) await clock.sleep(wait);

    let confirm = certificate;
    let lost = 0;
    while (mine === run) {
      let answer: components["schemas"]["HuePairing"];
      try {
        const got = await ask(id, confirm);
        if (mine !== run) return;
        answer = got;
        lost = 0;
        // Only once: with it, a request after the result would start a new pairing
        confirm = undefined;
      } catch (cause) {
        if (mine !== run) return;
        const unanswered = cause instanceof ApiError && cause.status === 0;
        if (unanswered && ++lost < LOST_AT_MOST) {
          await clock.sleep(POLL_MS);
          continue;
        }
        return tell({ phase: "failed", message: cause instanceof Error ? cause.message : String(cause) });
      }
      const { state, message } = answer;
      if (state !== "waiting") {
        kept = { id, until: clock.now() + KEPT_MS };
        if (state === "paired" || state === "timeout") return tell({ phase: state });
        const fingerprint = answer.certificate_sha256;
        // Asked again for the one just confirmed, it is a failure and not a question
        if (fingerprint && fingerprint !== certificate) return tell({ phase: "certificate", fingerprint });
        return tell({ phase: "failed", message });
      }
      const seconds = answer.seconds_left;
      tell(seconds === undefined ? { phase: "asking" } : { phase: "button", seconds });
      await clock.sleep(POLL_MS);
    }
  }

  return {
    start: (id: string): Promise<void> => follow(id),
    /** The person said the certificate is their bridge's. */
    confirm: (id: string, fingerprint: string): Promise<void> => follow(id, fingerprint),
    /** Stops asking; the node ends its pairing by itself. */
    stop(): void {
      run++;
    },
  };
}
