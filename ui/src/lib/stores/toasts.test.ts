import { get } from "svelte/store";
import { afterEach, describe, expect, it, vi } from "vitest";

import { dismiss, TOAST_ACTION_MS, TOAST_MS, toast, toasts, undoToast } from "./toasts";

describe("toasts", () => {
  afterEach(() => {
    dismiss();
    vi.useRealTimers();
  });

  it("stays longer when it offers an action", () => {
    vi.useFakeTimers();
    toast("Saved");
    vi.advanceTimersByTime(TOAST_MS);
    expect(get(toasts)).toBeNull();
    undoToast("Cleared", () => undefined);
    vi.advanceTimersByTime(TOAST_ACTION_MS - 1);
    expect(get(toasts)?.action?.label).toBe("Undo");
    vi.advanceTimersByTime(1);
    expect(get(toasts)).toBeNull();
  });

  it("gives each message its own time", () => {
    vi.useFakeTimers();
    toast("One");
    vi.advanceTimersByTime(TOAST_MS - 1);
    toast("Two");
    vi.advanceTimersByTime(TOAST_MS - 1);
    expect(get(toasts)?.message).toBe("Two");
  });
});
