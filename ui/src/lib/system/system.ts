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

/** The node's own name for a backup, made here because a fetched download loses it. */
export function backupName(at: Date): string {
  const date = `${at.getUTCFullYear()}${two(at.getUTCMonth() + 1)}${two(at.getUTCDate())}`;
  return `folo-backup-${date}-${two(at.getUTCHours())}${two(at.getUTCMinutes())}${two(at.getUTCSeconds())}.zip`;
}

/** Why a restore was refused, naming the file in the archive when the node does. */
export function restoreError(error: unknown): string {
  if (!(error instanceof ApiError)) return String(error);
  const { path, reason } = error.details;
  if (typeof path === "string" && path) return `${path}: ${typeof reason === "string" ? reason : error.message}`;
  return error.message;
}
