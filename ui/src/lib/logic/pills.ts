// What the status pills say (docs/specs/ui-parity-checklist.md §1).
import type { LiveStatus, Zone } from "../api/types";

export interface PillState {
  label: string;
  status: "ok" | "warn" | "err" | "off";
}

type Screen = LiveStatus["sources"][string]["screen"];
type Input = LiveStatus["sources"][string]["input"];

/** The audio device, or why there is none. `online` is whether the live channel is up. */
export function audioPill(online: boolean, input: Input): PillState {
  if (!online) return { label: "Offline", status: "err" };
  if (!input) return { label: "No audio", status: "warn" };
  if (input.state === "ok") return { label: input.label, status: "ok" };
  return { label: input.message || "No audio", status: "warn" };
}

/** Whether the zone's lights get its colours, from the zone and the providers that drive it. */
export function outputPill(zone: Pick<Zone, "active" | "targets">, status: LiveStatus | null): PillState {
  if (!zone.active) return { label: "Output off", status: "off" };
  for (const id of new Set(zone.targets.map((t) => t.provider.instance))) {
    const provider = id ? status?.providers[id] : undefined;
    if (provider?.state === "error" || provider?.state === "disconnected") {
      return { label: provider.message || "A provider is disconnected", status: "err" };
    }
  }
  if (!zone.targets.length) return { label: "No lights in this zone", status: "warn" };
  return { label: "Output on", status: "ok" };
}

/**
 * Frames a second. The engine renders one for each packet of audio, and one for
 * each picture of the screen while no audio comes (ADR-0037 D11); 0 while
 * nothing plays, as the studio showed it.
 */
export function fpsLabel(online: boolean, input: Input, screen?: Screen): string {
  if (!online || (!input && !screen)) return "– fps";
  const pictures = screen?.state === "capturing" ? screen.fps : 0;
  return `${Math.round(input?.packets_per_s || pictures)} fps`;
}
