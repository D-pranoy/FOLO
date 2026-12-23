import { describe, expect, it } from "vitest";

import { ApiError } from "../api/client";
import { backupName, filterLines, logTime, restoreError, type LogLine } from "./system";

const line = (level: LogLine["level"], message: string, source = "node"): LogLine => ({
  time_ms: 0,
  level,
  source,
  message,
});

describe("filterLines", () => {
  const lines = [line("error", "Bridge gone", "hue"), line("warn", "Slow"), line("info", "Started")];

  it("keeps the level asked for and everything worse", () => {
    expect(filterLines(lines, "warn", "").map((l) => l.message)).toEqual(["Bridge gone", "Slow"]);
    expect(filterLines(lines, "trace", "")).toHaveLength(3);
  });

  it("searches the source and the message, whatever their case", () => {
    expect(filterLines(lines, "trace", " HUE ")).toHaveLength(1);
    expect(filterLines(lines, "trace", "start")).toHaveLength(1);
    expect(filterLines(lines, "error", "slow")).toEqual([]);
  });
});

describe("times and names", () => {
  it("writes a log time in local time", () => {
    expect(logTime(new Date(2026, 0, 2, 3, 4, 5).getTime())).toBe("01-02 03:04:05");
  });

  it("names a backup by its UTC time", () => {
    expect(backupName(new Date(Date.UTC(2026, 11, 3, 4, 5, 6)))).toBe("folo-backup-20261203-040506.zip");
  });
});

describe("restoreError", () => {
  it("names the file the node refused", () => {
    const error = new ApiError(422, "structural_error", "refused", { path: "zones.json", reason: "not JSON" });
    expect(restoreError(error)).toBe("zones.json: not JSON");
  });

  it("gives the message otherwise", () => {
    expect(restoreError(new ApiError(422, "incompatible", "made by a newer FOLO"))).toBe("made by a newer FOLO");
  });
});
