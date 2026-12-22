/** The custom properties of tokens.css, without their dashes, on one line each. */
export function parseTokens(css: string): Record<string, string> {
  const tokens: Record<string, string> = {};
  const code = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const match of code.matchAll(/--([a-z0-9-]+)\s*:\s*([^;]+);/g)) {
    const [, name = "", value = ""] = match;
    tokens[name] = value.trim().replace(/\s+/g, " ").replaceAll("( ", "(");
  }
  return tokens;
}
