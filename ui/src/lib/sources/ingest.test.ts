import { describe, expect, it } from "vitest";

import { ApiError } from "../api/client";
import type { Zone } from "../api/types";
import {
  askable,
  drawsOn,
  endpoint,
  issueFailure,
  lastUsed,
  places,
  programsFor,
  unlimited,
  type IngestToken,
} from "./ingest";
import { sourceName, type Ranked } from "./sources";

const token = (over: Partial<IngestToken> = {}): IngestToken => ({
  id: "ingest-1",
  name: "Game",
  kind: "surfaces",
  surfaces: [{ zone: "a", surface: "main", exists: true }],
  created: 1,
  last_used: 0,
  connected: false,
  ...over,
});

const surface = (zoneId: string, surfaceId: string, title: string): Ranked => ({
  key: `${zoneId}/${surfaceId}`,
  zoneId,
  surfaceId,
  title,
  sources: [],
  blend: false,
});

describe("asking for a token", () => {
  it("needs a name, and surfaces on a controller only", () => {
    expect(askable("Game", ["main"], false)).toBe(true);
    expect(askable("  ", ["main"], false)).toBe(false);
    expect(askable("x".repeat(65), ["main"], false)).toBe(false);
    expect(askable("Game", [], false)).toBe(false);
    expect(
      askable(
        "Game",
        Array.from({ length: 17 }, (_, i) => String(i)),
        false,
      ),
    ).toBe(false);
    expect(askable("Script", [], true)).toBe(true);
  });

  it("asks for a surface by its zone too, as another zone may have the same id", () => {
    const all = [surface("a", "main", "Desk"), surface("b", "main", "TV"), surface("b", "wall", "TV · canvas")];
    expect(places(all, ["b/main"])).toEqual([{ zone: "b", surface: "main" }]);
  });
});

describe("the warning about flashes", () => {
  it("names the chosen zones without the limiter, each once", () => {
    const zone = (id: string, enabled: boolean): Zone => ({ id, name: id, flash_limiter: { enabled } }) as Zone;
    const zones = [zone("a", false), zone("b", true), zone("c", false)];
    const at = (id: string, on: string): { zone: string; surface: string } => ({ zone: id, surface: on });
    expect(unlimited(zones, [at("a", "x"), at("a", "y"), at("b", "x")]).map((z) => z.id)).toEqual(["a"]);
    expect(unlimited(zones, [])).toEqual([]);
  });
});

describe("a token that wasn't made", () => {
  it("says so when the answer was lost, as the token may count already", () => {
    expect(issueFailure(new ApiError(0, "network", "gone"), "Game")).toMatch(/answer was lost.*Game.*revoke it/);
    expect(issueFailure(new ApiError(409, "list_full", "full"), "Game")).toMatch(/as many tokens as it can/);
    expect(issueFailure(new ApiError(404, "not_found", "no such surface"), "Game")).toBe(
      "Couldn't add Game: no such surface",
    );
  });
});

describe("a token", () => {
  it("says where it draws and when it was used", () => {
    const surfaces = [surface("a", "main", "Desk"), surface("b", "main", "TV")];
    expect(drawsOn(token(), surfaces)).toBe("Draws on Desk");
    const gone = token({ surfaces: [{ zone: "a", surface: "old", exists: false }] });
    expect(drawsOn(gone, surfaces)).toBe("Draws on nothing (old is gone)");
    expect(drawsOn(token({ kind: "local", surfaces: [] }), surfaces)).toBe("The surfaces assigned to this computer");
    expect(lastUsed(token())).toBe("Never used");
    expect(lastUsed(token({ last_used: 5 }))).toMatch(/^Last used /);
    expect(lastUsed(token({ last_used: 5, connected: true }))).toBe("Connected");
  });

  it("has its name in the priority lists of its own surfaces", () => {
    const tokens = [
      token(),
      token({ id: "ingest-2", surfaces: [{ zone: "b", surface: "main", exists: true }] }),
      token({ id: "ingest-3", kind: "local", surfaces: [] }),
    ];
    expect(programsFor(tokens, "a", "main").map((t) => t.id)).toEqual(["ingest-1"]);
    expect(sourceName([], "ingest-1", tokens)).toBe("Game (program)");
    expect(sourceName([], "ingest-9", tokens)).toBe("Unknown source (ingest-9)");
  });
});

describe("endpoint", () => {
  it("is on the page's own address and never holds a token", () => {
    expect(endpoint({ protocol: "http:", host: "tv.local:8777" }, false)).toBe(
      "ws://tv.local:8777/api/v1/ingest/surfaces",
    );
    expect(endpoint({ protocol: "http:", host: "127.0.0.1:8777" }, true)).toBe(
      "ws://127.0.0.1:8777/api/v1/ingest/local",
    );
  });
});
