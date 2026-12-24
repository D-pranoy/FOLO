// Switching a node's role (docs/decisions/ADR-0056-role-switching.md): what the
// System page asks for and says.

import { ApiError } from "../api/client";
import type { components } from "../api/schema";
import { LOCAL } from "../sources/sources";
import type { Source } from "../stores/source";

export type HandedOver = components["schemas"]["HandedOverSources"]["sources"][number];

/** This controller's own sources, which could go with it: paired ones, not its own engine. */
export function ownSources(sources: readonly Source[]): Source[] {
  return sources.filter((s) => s.id !== LOCAL && s.public_key);
}

/** What became of a source, for the person who decides whether to go on. */
export function moved(source: HandedOver): string {
  if (source.state === "handed_over") return `${source.name}: moved`;
  if (source.state === "offline") return `${source.name}: offline, so it stays here`;
  if (source.state === "refused") return `${source.name}: stays here. ${source.message ?? ""}`.trim();
  return `${source.name}: no answer. It may have moved; check it on the other controller.`;
}

/** What a failed switch says. */
export function switchFailure(error: unknown): string {
  if (!(error instanceof ApiError)) return String(error);
  if (error.code === "loopback_only") return "Open this page on the computer that is to change.";
  if (error.code === "overridden") {
    const by = error.details["by"];
    return `The role is fixed by ${typeof by === "string" ? by : "a variable or a flag"}. Change it there.`;
  }
  return error.message;
}
