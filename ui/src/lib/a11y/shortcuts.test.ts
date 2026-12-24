import { afterEach, describe, expect, it } from "vitest";

import { brightnessKey, duplicateKey, segmentAt, setCharacterKeys, taken, undoKey } from "./shortcuts";

/** A key pressed on something `closest` finds a field around, or not. */
const press = (key: string, change: object = {}, field = false) => ({
  key,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  repeat: false,
  defaultPrevented: false,
  isComposing: false,
  target: { closest: () => (field ? {} : null) } as unknown as EventTarget,
  ...change,
});

describe("the page's shortcuts", () => {
  afterEach(() => setCharacterKeys(true));

  it("leave alone what is typed, composed or already taken", () => {
    expect(taken(press("Delete"))).toBe(false);
    expect(taken(press("Delete", {}, true))).toBe(true);
    expect(taken(press("Delete", { isComposing: true }))).toBe(true);
    expect(taken(press("Escape", { defaultPrevented: true }))).toBe(true);
    // The window itself has no `closest`
    expect(taken(press("Escape", { target: {} }))).toBe(false);
  });

  it("change the brightness by bracket, also where AltGr types it", () => {
    expect([brightnessKey(press("[")), brightnessKey(press("]")), brightnessKey(press("a"))]).toEqual([-1, 1, 0]);
    expect(brightnessKey(press("[", {}, true))).toBe(0);
    expect(brightnessKey(press("[", { metaKey: true }))).toBe(0);
    const altGr = { ctrlKey: true, altKey: true, getModifierState: (name: string) => name === "AltGraph" };
    expect(brightnessKey(press("]", altGr))).toBe(1);
  });

  it("have a switch for the single characters alone", () => {
    setCharacterKeys(false);
    expect(brightnessKey(press("["))).toBe(0);
    expect(undoKey(press("z", { ctrlKey: true }))).toBe(true);
  });

  it("delete the segment in focus, and none from a slider or a menu", () => {
    const inside = (selector: string, segment?: string) =>
      ({
        closest: (asked: string) => (asked === selector ? { dataset: { segment } } : null),
      }) as unknown as EventTarget;
    expect(segmentAt(inside("[data-segment]", "b"), "a")).toBe("b");
    expect(segmentAt(inside("[data-segments]"), "a")).toBe("a");
    expect(segmentAt(inside("[data-segments]"), null)).toBeNull();
    for (const elsewhere of [inside("input"), inside("dialog"), {} as EventTarget, null]) {
      expect(segmentAt(elsewhere, "a")).toBeNull();
    }
  });

  it("duplicate with Ctrl or ⌘ and D, but not from a form control", () => {
    expect(duplicateKey(press("d", { ctrlKey: true }))).toBe(true);
    expect(duplicateKey(press("d"))).toBe(false);
    expect(duplicateKey(press("d", { metaKey: true }, true))).toBe(false);
  });

  it("undo with Ctrl or ⌘ and Z, not redo", () => {
    expect(undoKey(press("z", { metaKey: true }))).toBe(true);
    expect(undoKey(press("Z", { ctrlKey: true, shiftKey: true }))).toBe(false);
    expect(undoKey(press("z"))).toBe(false);
    expect(undoKey(press("z", { ctrlKey: true, repeat: true }))).toBe(false);
    expect(undoKey(press("z", { ctrlKey: true }, true))).toBe(false);
  });
});
