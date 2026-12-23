import { describe, expect, it } from "vitest";

import { routeHref, routeOf, ROUTES, subrouteOf } from "./routes";

describe("routes", () => {
  it("reads back every section it links to", () => {
    for (const [route] of ROUTES) expect(routeOf(routeHref(route))).toBe(route);
  });

  it("takes what it doesn't know for Home", () => {
    expect(routeOf("")).toBe("home");
    expect(routeOf("#/nowhere")).toBe("home");
    expect(routeOf("#/zones/abc")).toBe("zones");
    expect(subrouteOf("#/scenes/edit")).toBe("edit");
    expect(subrouteOf("#/scenes")).toBe("");
  });
});
