import { describe, expect, it } from "vitest";

import { newcomers, usedBy } from "./joined";

const now = (ids: string[], linked: string[] = ids) => ({ ids, linked: (id: string) => linked.includes(id) });
const since = (before: string[], away: string[] = []) => ({ before, away });

describe("who joined since", () => {
  it("is never the node's own engine, saved while the wizard waited", () => {
    expect(newcomers(since([]), now(["local"]))).toEqual([]);
    expect(usedBy(true, since([]), now(["local", "tv"]))).toBe("tv");
  });

  it("takes in a source that was listed before and linked again", () => {
    expect(newcomers(since(["tv"]), now(["tv"]))).toEqual([]);
    expect(newcomers(since(["tv"], ["tv"]), now(["tv"], []))).toEqual([]);
    expect(newcomers(since(["tv"], ["tv"]), now(["tv"]))).toEqual(["tv"]);
  });
});

describe("who used the invite", () => {
  it("is nobody while the invite is open, whoever else joins", () => {
    expect(usedBy(false, since([]), now(["tv"]))).toBeUndefined();
  });

  it("is a person's to say when it could be several, or one that only came back", () => {
    expect(usedBy(true, since([]), now(["tv", "desk"]))).toBeUndefined();
    expect(usedBy(true, since(["tv"], ["tv"]), now(["tv", "desk"]))).toBeUndefined();
    expect(usedBy(true, since(["tv"], ["tv"]), now(["tv"]))).toBeUndefined();
  });
});
