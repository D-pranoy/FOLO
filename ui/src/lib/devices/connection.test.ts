import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import type { ProviderInstance } from "../api/types";
import { fieldsOf, problemOf, valuesOf, withConnection } from "./connection";

interface Schema {
  $defs: Record<string, { properties: Record<string, Record<string, unknown>> }>;
}
const { $defs } = JSON.parse(
  readFileSync(new URL("../../../../specs/schema/providers.json", import.meta.url), "utf8"),
) as Schema;

const hyperion: ProviderInstance = {
  id: "h1",
  kind: "hyperion",
  name: "TV",
  enabled: true,
  rate_hz: 40,
  output: "element",
  settings: { kind: "hyperion", host: "tv.test", port: 19444, priority: 100, origin: "FOLO" },
};

describe("a provider's connection", () => {
  it("has the limits of the contract", () => {
    for (const [kind, name] of [
      ["hyperion", "HyperionSettings"],
      ["wled", "WledSettings"],
      ["hue", "HueSettings"],
    ] as const) {
      for (const field of fieldsOf({ kind })) {
        const of = field.key === "rate_hz" ? "ProviderInstance" : name;
        const rule = $defs[of]?.properties[field.key];
        if (field.kind === "number") expect([rule?.minimum, rule?.maximum], field.key).toEqual([field.min, field.max]);
        if (field.kind === "text") expect(rule?.maxLength, field.key).toBe(field.maxLength);
        if (field.kind === "choice") expect(rule?.enum, field.key).toEqual(field.options.map(([value]) => value));
      }
    }
  });

  it("is read from the instance and written back, the rest untouched", () => {
    const values = valuesOf(hyperion);
    expect(values).toEqual({ host: "tv.test", port: 19444, priority: 100, origin: "FOLO", rate_hz: 40 });
    const next = withConnection(hyperion, " ", { ...values, host: " other.test ", rate_hz: 25 });
    expect(next).toEqual({
      ...hyperion,
      rate_hz: 25,
      settings: { ...hyperion.settings, host: "other.test" },
    });
    expect(hyperion.rate_hz).toBe(40);
  });

  it("is refused when a value is missing or out of range", () => {
    const field = (key: string) => {
      const found = fieldsOf(hyperion).find((f) => f.key === key);
      if (!found) throw new Error(key);
      return found;
    };
    expect(problemOf(field("host"), " ")).toBe("Address is missing");
    expect(problemOf(field("port"), 0)).toBe("Port: a whole number from 1 to 65535");
    expect(problemOf(field("port"), null)).not.toBeNull();
    expect(problemOf(field("port"), 19445)).toBeNull();
  });
});
