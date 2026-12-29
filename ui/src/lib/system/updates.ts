// What the Updates section works out from the update table (client API, `/updates`).

import type { components } from "../api/schema";

export type NodeUpdate = components["schemas"]["NodeUpdate"];
export type UpdatePolicy = components["schemas"]["UpdatePolicy"];

/** How a person updates an install that doesn't update itself. */
const BY_HAND: Partial<Record<NodeUpdate["install_type"], string>> = {
  deb: "Update it with the system's package manager (apt).",
  rpm: "Update it with the system's package manager (dnf).",
  aur: "Update it with your AUR helper.",
  docker: "Update it with: docker compose pull && docker compose up -d",
};

export function byHand(row: NodeUpdate): string {
  // The node says how when it knows
  return row.available && !row.installs && !row.message ? (BY_HAND[row.install_type] ?? "") : "";
}

/** Whether something is happening that is worth asking about often. */
export function busy(rows: readonly NodeUpdate[]): boolean {
  return rows.some((row) => ["downloading", "ready", "installing"].includes(row.state));
}

/** Whether the row offers its update for approval. */
export function approvable(row: NodeUpdate, policy: UpdatePolicy | null): boolean {
  if (!row.available || row.approved || !row.installs) return false;
  return policy !== null && policy.mode !== "notify" && row.state !== "installing";
}

/** The rows "Update all" is for: what was skipped or has failed is approved one by one. */
export function forAll(rows: readonly NodeUpdate[], policy: UpdatePolicy | null): NodeUpdate[] {
  return rows.filter((row) => approvable(row, policy) && !row.skipped && row.state !== "failed");
}

/** The rows as "Update all" approves them: each with the version it shows. */
export function shownUpdates(rows: readonly NodeUpdate[]): { node: string; version: string }[] {
  return rows.map((row) => ({ node: row.node, version: row.available }));
}

export function refusedMessage(count: number): string {
  return count === 1
    ? "One update has changed and wasn't approved. Look at it again."
    : `${count} updates have changed and weren't approved. Look at them again.`;
}

const WAITS: Record<NodeUpdate["waiting"], string> = {
  "": "",
  controller: "Approved, after the controller's own update",
  window: "Approved, in the maintenance window",
  offline: "Approved, once it is connected",
};

/** What a row's pill says, and its colour. */
export function pill(row: NodeUpdate): { label: string; status: "ok" | "warn" | "err" | "off" } {
  if (row.state === "downloading" && !row.waiting) {
    return { label: `Downloading ${Math.floor(row.progress * 100)}%`, status: "warn" };
  }
  if (row.state === "installing") return { label: "Installing", status: "warn" };
  if (row.state === "failed") return { label: "Failed", status: "err" };
  if (row.waiting) return { label: WAITS[row.waiting], status: "warn" };
  if (row.approved) return { label: "Approved", status: "warn" };
  if (row.skipped) return { label: "Skipped", status: "off" };
  if (row.available) return { label: "Update available", status: "warn" };
  // Without a reason to doubt it: a node that takes no updates isn't up to date
  if (row.message || !row.checked) return { label: "Not known", status: "off" };
  return { label: "Up to date", status: "ok" };
}

/** When the nodes were last checked, in the browser's own time zone. */
export function lastChecked(row: NodeUpdate | undefined): string {
  return row?.checked ? `Last checked ${new Date(row.checked * 1000).toLocaleString()}` : "Not checked yet";
}
