// What the System page works out from the node's answers (client API, `/system`).

import { ApiError } from "../api/client";
import type { components } from "../api/schema";

export type SystemInfo = components["schemas"]["SystemSettings"];
export type NodeStatus = components["schemas"]["NodeStatus"];
export type LogLine = components["schemas"]["LogLine"];
export type Level = LogLine["level"];

/** Most severe first. */
export const LEVELS: readonly Level[] = ["error", "warn", "info", "debug", "trace"];
export const LINE_COUNTS = [200, 500, 2000, 10000] as const;
/** The largest backup the node takes (client API, conventions). */
export const MAX_RESTORE_BYTES = 256 * 1024 * 1024;

/** The lines at least as severe as `least` that hold `search`, in their order. */
export function filterLines(lines: readonly LogLine[], least: Level, search: string): LogLine[] {
  const limit = LEVELS.indexOf(least);
  const wanted = search.trim().toLowerCase();
  return lines.filter(
    (line) =>
      LEVELS.indexOf(line.level) <= limit &&
      (!wanted || `${line.source} ${line.message}`.toLowerCase().includes(wanted)),
  );
}

const two = (value: number): string => String(value).padStart(2, "0");

/** The time of a log line, in the browser's own time zone. */
export function logTime(time_ms: number): string {
  const at = new Date(time_ms);
  return `${two(at.getMonth() + 1)}-${two(at.getDate())} ${two(at.getHours())}:${two(at.getMinutes())}:${two(at.getSeconds())}`;
}

/** The name the node gives a backup, made here because a fetched download loses it. */
export function backupName(at: Date): string {
  const date = `${at.getUTCFullYear()}${two(at.getUTCMonth() + 1)}${two(at.getUTCDate())}`;
  return `folo-backup-${date}T${two(at.getUTCHours())}${two(at.getUTCMinutes())}${two(at.getUTCSeconds())}Z.zip`;
}

/**
 * What a failed restore says, naming the file in the archive when the node
 * does. Without an answer, or with a server error, the node may have restored
 * all the same, or finish doing so when it next starts.
 */
export function restoreFailure(error: unknown): string {
  if (!(error instanceof ApiError)) return `Nothing was restored. ${String(error)}`;
  if (error.code === "network" || error.status >= 500) {
    return `The restore wasn't confirmed: the backup may or may not be restored, now or when FOLO next starts. Check before trying again. (${error.message})`;
  }
  const { path, reason } = error.details;
  const why =
    typeof path === "string" && path
      ? `${path}: ${typeof reason === "string" ? reason : error.message}`
      : error.message;
  return `Nothing was restored. ${why}`;
}

/** What a reload of the settings did. */
export function reloadMessage(applied: readonly string[], restart: readonly string[]): string {
  if (applied.length) return `Applied: ${applied.join(", ")}`;
  return restart.length ? "Nothing applies until FOLO restarts" : "Nothing had changed";
}
