import { describe, expect, it, vi } from "vitest";

import { watchSource } from "./topics";

describe("watchSource", () => {
  it("subscribes to each part of the source, and ends them all", () => {
    const stop = vi.fn();
    const subscribe = vi.fn(() => stop);

    const end = watchSource({ subscribe }, "desk", ["input", "beat", "media"]);
    expect(subscribe.mock.calls).toEqual([["input:desk"], ["beat:desk"], ["media:desk"]]);
    expect(stop).not.toHaveBeenCalled();

    end();
    expect(stop).toHaveBeenCalledTimes(3);
  });
});
