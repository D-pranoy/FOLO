import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { rangeOf, type ParamsSchema } from "./params";

const show = JSON.parse(readFileSync(new URL("../../../../specs/schema/show.json", import.meta.url), "utf8")) as {
  $defs: { AudioVisualizerParams: ParamsSchema };
};
const schema = show.$defs.AudioVisualizerParams;
const none = { min: 0, max: 1 };

describe("parameter limits", () => {
  it("come from the schema", () => {
    expect(rangeOf(schema, "attack", none)).toEqual({ min: 0, max: 2000 });
    expect(rangeOf(schema, "release", none)).toEqual({ min: 0, max: 5000 });
  });

  it("follow the trigger for thresholds", () => {
    expect(rangeOf(schema, "threshold", none, "hits")).toEqual({ min: 0, max: 39 });
    expect(rangeOf(schema, "ceiling", none, "beat")).toEqual({ min: -119, max: 0 });
  });

  it("fall back without a schema", () => {
    expect(rangeOf(undefined, "gain", none)).toEqual(none);
  });
});
