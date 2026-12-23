import { get } from "svelte/store";
import { afterEach, describe, expect, it, vi } from "vitest";

import { act, dismiss, TOAST_ACTION_MS, TOAST_MS, toast, toasts, undoToast } from "./toasts";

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

  it("never drops a pending Undo", () => {
    vi.useFakeTimers();
    const undone: string[] = [];
    undoToast("Cleared", () => undone.push("clear"));
    toast("Saved");
    expect(get(toasts)).toMatchObject({ message: "Cleared · Saved", action: { label: "Undo" } });
    undoToast("Split", () => undone.push("split"));
    act();
    expect(get(toasts)?.message).toBe("Cleared · Saved");
    act();
    expect(undone).toEqual(["split", "clear"]);
    expect(get(toasts)).toBeNull();
  });

  it("keeps a separator in the pending message whole", () => {
    undoToast("Deleted 1 \u00b7 Sub", () => undefined);
    toast("Saved");
    toast("Sent");
    expect(get(toasts)?.message).toBe("Deleted 1 \u00b7 Sub \u00b7 Sent");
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
