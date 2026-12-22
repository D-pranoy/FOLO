/** Settings → Appearance (docs/specs/visual-design.md#performance-rules). */
const KEY = "studio.reduceTransparency";

/** Whether the Reduce transparency setting is on in this browser. */
export function reduceTransparency(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false; // storage blocked: the default
  }
}

/** Puts the setting on the document, where base.css reads it. */
export function applyAppearance(reduce = reduceTransparency()): void {
  document.documentElement.toggleAttribute("data-reduce-transparency", reduce);
}

export function setReduceTransparency(reduce: boolean): void {
  try {
    localStorage.setItem(KEY, reduce ? "1" : "0");
  } catch {
    // storage blocked: the setting holds until the page is closed
  }
  applyAppearance(reduce);
}
