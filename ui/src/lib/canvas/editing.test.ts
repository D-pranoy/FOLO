import { afterEach, describe, expect, it, vi } from "vitest";

import { createEditing } from "./editing.svelte";

describe("whether a canvas's keys edit", () => {
  afterEach(() => void vi.unstubAllGlobals());

  /** A canvas the browser draws a focus ring on, or not. */
  const canvas = (ring: boolean): Element => ({ matches: () => ring }) as unknown as Element;
  const active = (element: Element | null): void => void vi.stubGlobal("document", { activeElement: element });
  const now = (editing: ReturnType<typeof createEditing>) => [editing.on, editing.waiting, editing.shown];

  it("they do once Tab reached it, and not after a click", () => {
    const editing = createEditing();
    expect(now(editing)).toEqual([false, false, false]);
    editing.focus(canvas(true));
    expect(now(editing)).toEqual([true, false, true]);
    editing.stop();
    expect(now(editing)).toEqual([false, true, false]);

    const clicked = createEditing();
    clicked.focus(canvas(false));
    expect(now(clicked)).toEqual([false, true, false]);
    clicked.start();
    expect(now(clicked)).toEqual([true, false, true]);
    clicked.end();
    expect(now(clicked)).toEqual([false, true, true]);
  });

  it("another window in between changes nothing, whatever ring the browser draws then", () => {
    for (const [started, ring] of [
      [true, false],
      [false, true],
    ] as const) {
      const editing = createEditing();
      const element = canvas(ring);
      if (started) editing.start();
      else editing.stop();
      const before = now(editing);
      // The window's blur leaves the canvas the active element
      active(element);
      editing.blur(element);
      expect(now(editing)).toEqual(before);
      editing.focus(element);
      expect(now(editing)).toEqual(before);
    }
  });

  it("leaving the canvas ends it, and coming back counts anew", () => {
    const editing = createEditing();
    const element = canvas(true);
    editing.start();
    active(null);
    editing.blur(element);
    expect(now(editing)).toEqual([false, false, false]);
    editing.focus(element);
    expect(editing.on).toBe(true);
  });
});
