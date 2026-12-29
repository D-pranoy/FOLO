// The Advanced switch: it reveals surfaces, mappings, calibration and raw
// configuration (docs/architecture/ui.md#navigation). Kept in this browser.
import { writable } from "svelte/store";

const KEY = "studio.advanced";

function saved(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false; // storage blocked: the default
  }
}

export const advanced = writable(saved());

export function setAdvanced(on: boolean): void {
  advanced.set(on);
  try {
    localStorage.setItem(KEY, on ? "1" : "0");
  } catch {
    // storage blocked: the setting holds until the page is closed
  }
}
