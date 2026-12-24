import { describe, expect, it } from "vitest";

import { ApiError } from "../api/client";
import type { Source } from "../stores/source";
import { moved, ownSources, switchFailure } from "./roles";

const source = (id: string, public_key: string): Source => ({ id, name: id, public_key }) as Source;

describe("ownSources", () => {
  it("leaves out the node's own engine and sources that aren't paired", () => {
    const all = [source("local", ""), source("attic", "key"), source("gone", "")];
    expect(ownSources(all).map((s) => s.id)).toEqual(["attic"]);
  });
});

describe("moved", () => {
  const of = (state: "handed_over" | "offline" | "refused" | "failed", message?: string): string =>
    moved({ id: "a", name: "Attic", state, ...(message ? { message } : {}) });

  it("says of each source where it is now", () => {
    expect(of("handed_over")).toBe("Attic: moved");
    expect(of("offline")).toContain("stays here");
    expect(of("refused", "the new controller refused the invite")).toBe(
      "Attic: stays here. the new controller refused the invite",
    );
    expect(of("failed")).toContain("may have moved");
  });
});

describe("switchFailure", () => {
  it("says what to do about it", () => {
    expect(switchFailure(new ApiError(403, "loopback_only", "x"))).toContain("on the computer");
    expect(switchFailure(new ApiError(409, "overridden", "x", { by: "FOLO_ROLE" }))).toContain("FOLO_ROLE");
    expect(switchFailure(new ApiError(504, "controller_unreachable", "no answer"))).toBe("no answer");
  });
});
