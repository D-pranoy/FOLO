import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { createLiveClient, STABLE_MS, type LiveHandlers, type LiveState } from "./live";
import { signalFrame, surfaceFrame } from "./test-frames";

class FakeSocket {
  readyState = 0;
  binaryType = "blob";
  sent: unknown[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: (() => void) | null = null;

  send(text: string): void {
    this.sent.push(JSON.parse(text));
  }
  close(): void {
    this.readyState = 3;
    this.onclose?.();
  }
  open(): void {
    this.readyState = 1;
    this.onopen?.();
  }
  say(type: string, data: unknown): void {
    this.onmessage?.({ data: JSON.stringify({ type, data }) });
  }
  frame(data: ArrayBuffer): void {
    this.onmessage?.({ data });
  }
}

function setup(extra: { key?: string; handlers?: LiveHandlers } = {}) {
  const sockets: FakeSocket[] = [];
  const states: LiveState[] = [];
  let hidden = false;
  let changed = (): void => undefined;
  const live = createLiveClient({
    url: "ws://node/api/v1/live",
    ...(extra.key ? { key: extra.key } : {}),
    handlers: { ...extra.handlers, state: (s) => states.push(s) },
    socket: () => {
      const socket = new FakeSocket();
      sockets.push(socket);
      return socket as unknown as WebSocket;
    },
    visibility: {
      hidden: () => hidden,
      watch(callback) {
        changed = callback;
        return () => (changed = () => undefined);
      },
    },
  });
  return {
    live,
    sockets,
    states,
    last: (): FakeSocket => sockets[sockets.length - 1] as FakeSocket,
    show(visible: boolean) {
      hidden = !visible;
      changed();
    },
  };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe("the live client", () => {
  it("authenticates first and subscribes to what is wanted, once a topic", () => {
    const t = setup({ key: "folo_c_test" });
    const drop = t.live.subscribe("status");
    t.live.subscribe("status");
    t.live.start();
    t.last().open();
    expect(t.last().sent).toEqual([{ auth: { key: "folo_c_test" } }, { subscribe: ["status"] }]);
    expect(t.states).toEqual(["connecting", "online"]);
    drop();
    expect(t.last().sent).toHaveLength(2);
  });

  it("unsubscribes when the last use of a topic goes", () => {
    const t = setup();
    t.live.start();
    t.last().open();
    const first = t.live.subscribe("zone:a");
    const second = t.live.subscribe("zone:a");
    first();
    first();
    second();
    expect(t.last().sent).toEqual([{ subscribe: ["zone:a"] }, { unsubscribe: ["zone:a"] }]);
  });

  it("names at most 64 topics in one message", () => {
    const t = setup();
    for (let i = 0; i < 70; i++) t.live.subscribe(`zone:${i}`);
    t.live.start();
    t.last().open();
    expect(t.last().sent.map((m) => (m as { subscribe: string[] }).subscribe.length)).toEqual([64, 6]);
  });

  it("hands messages to their handlers and ignores junk", () => {
    const handlers = { status: vi.fn(), levels: vi.fn(), configChanged: vi.fn(), event: vi.fn() };
    const t = setup({ handlers });
    t.live.start();
    t.last().open();
    for (const [type, name] of [
      ["status", "status"],
      ["levels", "levels"],
      ["config_changed", "configChanged"],
      ["event", "event"],
    ] as const) {
      t.last().say(type, { n: type });
      expect(handlers[name]).toHaveBeenCalledWith({ n: type });
    }
    t.last().onmessage?.({ data: "{not json" });
  });

  it("gives each binary topic the frames of its index", () => {
    const spectrum = vi.fn();
    const surface = vi.fn();
    const t = setup();
    t.live.start();
    t.last().open();
    t.live.subscribe("spectrum:local", spectrum);
    const drop = t.live.subscribe("surface:main", surface);
    t.last().say("subscribed", { topics: { "spectrum:local": { index: 0 } } });
    t.last().say("subscribed", { topics: { "surface:main": { index: 1 } } });
    t.last().frame(signalFrame(0, [-3]));
    t.last().frame(surfaceFrame(1, 1, 1, "rgb8", [1, 2, 3]));
    // A signal's index says nothing about surfaces
    t.last().frame(surfaceFrame(0, 1, 1, "rgb8", [1, 2, 3]));
    expect(spectrum).toHaveBeenCalledTimes(1);
    expect(surface).toHaveBeenCalledTimes(1);

    drop();
    t.last().frame(surfaceFrame(1, 1, 1, "rgb8", [1, 2, 3]));
    expect(surface).toHaveBeenCalledTimes(1);
    // The acknowledgement of a topic dropped meanwhile maps nothing
    t.last().say("subscribed", { topics: { "surface:main": { index: 1 } } });
    const wall = vi.fn();
    t.live.subscribe("surface:wall", wall);
    t.last().frame(surfaceFrame(1, 1, 1, "rgb8", [1, 2, 3]));
    expect(wall).not.toHaveBeenCalled();
  });

  it("reconnects with backoff and subscribes again", () => {
    const t = setup();
    t.live.subscribe("status");
    t.live.start();
    t.last().open();
    t.last().close();
    expect(t.states).toEqual(["connecting", "online", "offline"]);
    for (const delay of [500, 1000, 2000, 4000, 8000, 8000]) {
      const before = t.sockets.length;
      vi.advanceTimersByTime(delay - 1);
      expect(t.sockets).toHaveLength(before);
      vi.advanceTimersByTime(1);
      expect(t.sockets).toHaveLength(before + 1);
      t.last().close();
    }
    // Still shown as offline while it retries
    expect(t.states).toEqual(["connecting", "online", "offline"]);
    vi.advanceTimersByTime(8000);
    t.last().open();
    expect(t.last().sent).toEqual([{ subscribe: ["status"] }]);
    vi.advanceTimersByTime(STABLE_MS);
    t.last().close();
    const before = t.sockets.length;
    vi.advanceTimersByTime(500);
    expect(t.sockets).toHaveLength(before + 1);
  });

  it("keeps backing off from a node that closes as soon as it has opened", () => {
    const t = setup();
    t.live.start();
    for (const delay of [500, 1000, 2000]) {
      t.last().open();
      t.last().close();
      const before = t.sockets.length;
      vi.advanceTimersByTime(delay - 1);
      expect(t.sockets).toHaveLength(before);
      vi.advanceTimersByTime(1);
      expect(t.sockets).toHaveLength(before + 1);
    }
  });

  it("closes while the page is hidden and reopens when shown", () => {
    const t = setup();
    t.live.start();
    t.last().open();
    t.show(false);
    expect(t.last().readyState).toBe(3);
    vi.advanceTimersByTime(60_000);
    expect(t.sockets).toHaveLength(1);
    expect(t.states.at(-1)).toBe("paused");
    t.show(true);
    expect(t.sockets).toHaveLength(2);
    t.show(true);
    expect(t.sockets).toHaveLength(2);
  });

  it("opens nothing for a page that starts hidden, and nothing after stop", () => {
    const t = setup();
    t.show(false);
    t.live.start();
    expect(t.sockets).toHaveLength(0);
    t.show(true);
    t.last().close();
    t.live.stop();
    vi.advanceTimersByTime(60_000);
    expect(t.sockets).toHaveLength(1);
    expect(t.states.at(-1)).toBe("stopped");
  });
});
