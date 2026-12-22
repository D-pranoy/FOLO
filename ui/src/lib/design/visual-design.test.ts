/** The token set against docs/specs/visual-design.md. */
import { readFileSync } from "node:fs";

import { expect, test } from "vitest";

import { contrast, parseColor, surfaces } from "./contrast";
import { parseTokens } from "./tokens";

const read = (path: string): string => readFileSync(new URL(path, import.meta.url), "utf8");
const tokens = parseTokens(read("../../styles/tokens.css"));
const spec = read("../../../../docs/specs/visual-design.md");

test("tokens.json is exported from tokens.css (npm run tokens)", async () => {
  await expect(`${JSON.stringify(tokens, null, 2)}\n`).toMatchFileSnapshot("../../styles/tokens.json");
});

test("every token the specification gives a value has that value", () => {
  const rows = [...spec.matchAll(/^\| `--([a-z0-9-]+)` \| `((?:#|rgba|blur|linear|inset)[^`]*)` \|/gm)];
  expect(rows.length).toBeGreaterThan(20);
  const flat = (value: string): string =>
    value
      .replace(/\s/g, "")
      .replace(/\b0\./g, ".")
      .replace(/(\.\d*?)0+(?=[,)])/g, "$1");
  for (const [, name = "", value = ""] of rows) {
    expect(flat(tokens[name] ?? ""), `--${name}`).toBe(flat(value));
  }
});

test("the glow colours are those of the specification's table", () => {
  const flat = (value: string): string =>
    value
      .replace(/\s/g, "")
      .replace(/\b0\./g, ".")
      .replace(/(\.\d*?)0+(?=[,)])/g, "$1");
  const table = spec.slice(spec.indexOf("## Background"), spec.indexOf("## Surface hierarchy"));
  const glows = Object.entries(tokens).filter(([name]) => name.startsWith("glow-"));
  expect(glows.map(([, value]) => flat(value)).sort()).toEqual(
    [...table.matchAll(/`(rgba\([^`]+\))`/g)].map(([, value = ""]) => flat(value)).sort(),
  );
});

test("body text meets AA over the brightest glow", () => {
  const all = surfaces(tokens);
  const pairs = Object.entries(all).flatMap(([surface, background]) =>
    // raised controls carry white or --text only
    (surface === "panel-3" ? ["text"] : ["text", "muted", "err-text"]).map((text) => ({
      pair: `--${text} on ${surface}`,
      ratio: contrast(parseColor(tokens[text] ?? ""), background),
    })),
  );
  expect(pairs.length).toBe(16);
  expect(pairs.filter(({ ratio }) => ratio < 4.5)).toEqual([]);
});

test("the contrast arithmetic matches WCAG", () => {
  expect(contrast(parseColor("#ffffff"), parseColor("#000000"))).toBeCloseTo(21);
  expect(contrast(parseColor("#777777"), parseColor("#ffffff"))).toBeCloseTo(4.48, 2);
});

test("the three ways to reduce transparency give the same surfaces", () => {
  const base = read("../../styles/base.css");
  const blocks = [...base.matchAll(/--glass: var\(--glass-solid\);\s*--glass-blur: none;/g)];
  expect(blocks.length).toBe(3);
  expect(base).toContain("@supports not ((backdrop-filter: blur(1px)) or (-webkit-backdrop-filter: blur(1px)))");
});
