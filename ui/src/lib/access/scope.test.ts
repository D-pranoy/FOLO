import { get, writable } from "svelte/store";
import { describe, expect, it, vi } from "vitest";

import { mockNode } from "../devices/mock-node";
import type { AppSnapshot, LiveSnapshot } from "../stores/session";
import { AGAIN_MS, followScope } from "./scope";

const refuse = (status: number, code: string) => Response.json({ error: { code, message: code } }, { status });

function setup() {
  const node = { answer: (): unknown => [] };
  const { client, sent } = mockNode({
    "GET /auth/requests": () => node.answer(),
    "GET /clients": () => refuse(403, "insufficient_scope"),
  });
  const app = writable({ loaded: false, signedOut: false } as AppSnapshot);
  const live = writable({ state: "stopped" } as LiveSnapshot);
  const scope = followScope({ client, app, live });
  const put = (state: LiveSnapshot["state"]): void => live.update((now) => ({ ...now, state }));
  const enter = (signedOut = false): void => app.update((now) => ({ ...now, loaded: true, signedOut }));
  return { node, client, sent, scope, put, enter };
}

const control = (): Response => refuse(403, "insufficient_scope");

describe("the scope of the session", () => {
  it("is read again when the live channel comes back, as after a change in another tab", async () => {
    const t = setup();
    expect(get(t.scope)).toBeNull();
    t.node.answer = control;
    t.enter();
    await vi.waitFor(() => expect(get(t.scope)).toBe("control"));
    t.put("online");
    await vi.waitFor(() => expect(t.sent).toHaveLength(2));

    // Another tab signs in with an admin key
    t.node.answer = () => [];
    t.put("offline");
    expect(get(t.scope)).toBe("control");
    t.put("online");
    await vi.waitFor(() => expect(get(t.scope)).toBe("admin"));
    t.scope.stop();
  });

  it("is everyday use from the first refusal on, whatever was refused", async () => {
    const t = setup();
    t.enter();
    await vi.waitFor(() => expect(get(t.scope)).toBe("admin"));
    await expect(t.client.get("/clients")).rejects.toMatchObject({ code: "insufficient_scope" });
    expect(get(t.scope)).toBe("control");
    t.scope.stop();
  });

  it("keeps what was known when it can't be read, and hides nothing before", async () => {
    const t = setup();
    t.node.answer = control;
    t.enter();
    await vi.waitFor(() => expect(get(t.scope)).toBe("control"));
    t.node.answer = () => refuse(500, "internal");
    t.put("online");
    await vi.waitFor(() => expect(t.sent).toHaveLength(2));
    await new Promise((resolve) => setTimeout(resolve));
    expect(get(t.scope)).toBe("control");
    t.scope.stop();

    const fresh = setup();
    fresh.node.answer = () => refuse(500, "internal");
    fresh.enter();
    await vi.waitFor(() => expect(get(fresh.scope)).toBe("admin"));
    // Only a guess, which the first-run setup mustn't settle on
    expect(get(fresh.scope.known)).toBe(false);
    fresh.node.answer = control;
    fresh.put("online");
    await vi.waitFor(() => expect(get(fresh.scope.known)).toBe(true));
    expect(get(fresh.scope)).toBe("control");
    fresh.scope.stop();
  });

  it("is asked for again when it couldn't be read, until it is known", async () => {
    vi.useFakeTimers();
    try {
      const t = setup();
      t.node.answer = () => refuse(500, "internal");
      t.enter();
      await vi.advanceTimersByTimeAsync(AGAIN_MS);
      expect(t.sent).toHaveLength(2);
      t.node.answer = control;
      await vi.advanceTimersByTimeAsync(AGAIN_MS);
      expect(get(t.scope)).toBe("control");
      await vi.advanceTimersByTimeAsync(10 * AGAIN_MS);
      expect(t.sent).toHaveLength(3);
      t.scope.stop();
    } finally {
      vi.useRealTimers();
    }
  });

  it("goes with the session, and an answer from before it doesn't count", async () => {
    const t = setup();
    t.enter();
    t.enter(true);
    await new Promise((resolve) => setTimeout(resolve));
    expect(get(t.scope)).toBeNull();
    t.scope.stop();
  });
});
