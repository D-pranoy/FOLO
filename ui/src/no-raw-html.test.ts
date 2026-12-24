import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";

// Names of songs, zones and presets come from outside, so nothing writes HTML by hand
it("no source writes raw HTML", () => {
  const root = fileURLToPath(new URL(".", import.meta.url));
  const files = readdirSync(root, { recursive: true, encoding: "utf8" }).filter(
    (name) => /\.(svelte|ts)$/.test(name) && !name.endsWith(".test.ts"),
  );
  expect(files.length).toBeGreaterThan(50);
  const raw = /\{@html|\.(inner|outer)HTML|insertAdjacentHTML|document\.write/;
  expect(files.filter((name) => raw.test(readFileSync(`${root}/${name}`, "utf8")))).toEqual([]);
});
