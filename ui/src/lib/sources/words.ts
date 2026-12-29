// What another computer says of itself before it is paired. Anyone can send
// anything here, also a text made to look like FOLO's own, above all like the
// code people compare (ADR-0045). So it is cut down to plain words first.

const LONGEST = 32;
/** More digits than this could be a code; "PC-2024" keeps its year. */
const MOST_DIGITS = 4;
/** Marks one letter may carry: enough for real scripts, too few to paint over other lines. */
const MOST_MARKS = 3;

// Four groups of four, as fingerprints are shown, whatever stands between them
const GROUPS =
  /(?<![a-z2-7])[a-z2-7]{4}([^\p{L}\p{N}]{0,3})[a-z2-7]{4}(?:[^\p{L}\p{N}]{0,3}[a-z2-7]{4}){2}(?![a-z2-7])/iu;

/** Whether it holds what could be read as a fingerprint: with a digit, or in groups that aren't words. */
function likeFingerprint(text: string): boolean {
  const [groups, between = ""] = GROUPS.exec(text.normalize("NFKC")) ?? [];
  return !!groups && (/\d/.test(groups) || !!between.trim());
}

/** One short line of it, without direction marks, line breaks, stacked marks or digits enough for a code; empty with a fingerprint in it. */
export function words(text: string): string {
  const line = text
    .replace(/[\p{Z}\s]+/gu, " ")
    // Controls, direction marks and other invisible characters
    .replace(/\p{C}/gu, "")
    .replace(new RegExp(`(\\p{M}{${MOST_MARKS}})\\p{M}+`, "gu"), "$1")
    .trim();
  // Only the key makes a fingerprint, so a name with one is no name (ADR-0058 D3)
  if (likeFingerprint(line)) return "";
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
