// What another computer says of itself before it is paired. Anyone can send
// anything here, also a text made to look like FOLO's own, above all like the
// code people compare (ADR-0045). So it is cut down to plain words first.

const LONGEST = 32;
/** More digits than this could be a code; "PC-2024" keeps its year. */
const MOST_DIGITS = 4;
/** Marks one letter may carry: enough for real scripts, too few to paint over other lines. */
const MOST_MARKS = 3;

/** One short line of it, without direction marks, line breaks, stacked marks or digits enough for a code. */
export function words(text: string): string {
  const line = text
    .replace(/[\p{Z}\s]+/gu, " ")
    // Controls, direction marks and other invisible characters
    .replace(/\p{C}/gu, "")
    .replace(new RegExp(`(\\p{M}{${MOST_MARKS}})\\p{M}+`, "gu"), "$1")
    .trim();
  // Any script's digits, also circled or full width ones
  const digits = line.match(/\p{N}/gu)?.length ?? 0;
  const shown = [...(digits > MOST_DIGITS ? line.replace(/\p{N}/gu, "•") : line)];
  return shown.length > LONGEST ? `${shown.slice(0, LONGEST - 1).join("")}…` : shown.join("");
}

/** The system a node names, `windows-x86_64` say, in this page's own words; empty for any other text. */
export function systemOf(platform: string): string {
  const names: Record<string, string> = { windows: "Windows", linux: "Linux", macos: "macOS" };
  const [system = ""] = platform.toLowerCase().split("-");
  return Object.hasOwn(names, system) ? (names[system] ?? "") : "";
}
