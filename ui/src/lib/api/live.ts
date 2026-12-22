// The live channel, GET /api/v1/live (docs/specs/client-api.md#live-websocket):
// reconnecting with backoff, counted topic subscriptions, JSON messages and
// binary frames, and closed while the page is hidden.

import { API_BASE } from "./client";
import { decodeFrame, type SignalFrame, type SurfaceFrame } from "./frames";
import type { ConfigChanged, Levels, LiveClientMessage, LiveEvent, LiveServerMessage, LiveStatus } from "./types";

/** `paused`: closed because the page is hidden, which isn't being offline. */
export type LiveState = "connecting" | "online" | "offline" | "paused" | "stopped";

export interface LiveHandlers {
  state?: (state: LiveState) => void;
  status?: (status: LiveStatus) => void;
  levels?: (levels: Levels) => void;
  configChanged?: (change: ConfigChanged) => void;
  event?: (event: LiveEvent) => void;
}

export type FrameHandler = (frame: SurfaceFrame | SignalFrame) => void;

export interface Visibility {
  hidden(): boolean;
  /** Calls back when `hidden()` may have changed; returns the remover. */
  watch(changed: () => void): () => void;
}

export interface LiveOptions {
  url?: string;
  /** For clients without the session cookie: sent as the first message. */
  key?: string;
  handlers?: LiveHandlers;
  socket?: (url: string) => WebSocket;
  visibility?: Visibility;
}

export interface LiveClient {
  start(): void;
  stop(): void;
  /**
   * Adds a use of a topic; the returned function takes it back. `frames` gets
   * the binary frames of a `spectrum:`, `surface:` or `target:` topic.
   */
  subscribe(topic: string, frames?: FrameHandler): () => void;
}

const FIRST_DELAY_MS = 500;
const MAX_DELAY_MS = 8000;
/** A connection open this long was a good one: the next retry starts over. */
export const STABLE_MS = 5000;
/** The most topics one message may name, and a connection may hold. */
const MAX_TOPICS = 64;

const pageVisibility: Visibility = {
  hidden: () => document.hidden,
  watch(changed) {
    document.addEventListener("visibilitychange", changed);
    return () => document.removeEventListener("visibilitychange", changed);
  },
};

/** The live channel of the node at `origin`. */
export function liveUrl(origin: string): string {
  return `${origin.replace(/^http/, "ws")}${API_BASE}/live`;
}

export function createLiveClient(options: LiveOptions = {}): LiveClient {
  const handlers = options.handlers ?? {};
  const visibility = options.visibility ?? pageVisibility;
  const open = options.socket ?? ((url: string) => new WebSocket(url));

  /** Topic: its uses, one entry each, with the use's frame handler if it has one. */
  const uses = new Map<string, Set<{ frames: FrameHandler | undefined }>>();
  /** Binary frame index: topic, as this connection's `subscribed` gave them. */
  const indices = new Map<string, string>();
  let socket: WebSocket | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let delay = FIRST_DELAY_MS;
  let openedAt: number | null = null;
  let unwatch: (() => void) | null = null;
  let state: LiveState = "stopped";

  function setState(next: LiveState): void {
    if (next === state) return;
    state = next;
    handlers.state?.(next);
  }

  function send(message: LiveClientMessage): void {
    // 1: WebSocket.OPEN
    if (socket?.readyState === 1) socket.send(JSON.stringify(message));
  }

  function sendTopics(kind: "subscribe" | "unsubscribe", topics: string[]): void {
    for (let i = 0; i < topics.length; i += MAX_TOPICS) {
      const part = topics.slice(i, i + MAX_TOPICS);
      send(kind === "subscribe" ? { subscribe: part } : { unsubscribe: part });
    }
  }

  // Signal and surface frames share the numbers, so the kind is part of the key
  const indexKey = (topic: string, index: number): string =>
    `${topic.startsWith("spectrum:") ? "signal" : "surface"} ${index}`;

  function forget(topic: string): void {
    for (const [key, name] of indices) if (name === topic) indices.delete(key);
  }

  function receive(data: unknown): void {
    if (data instanceof ArrayBuffer) {
      const frame = decodeFrame(data);
      if (!frame) return;
      const topic = indices.get(`${frame.kind} ${frame.index}`);
      if (topic === undefined) return;
      for (const use of uses.get(topic) ?? []) use.frames?.(frame);
      return;
    }
    let message: LiveServerMessage;
    try {
      message = JSON.parse(String(data)) as LiveServerMessage;
    } catch {
      return;
    }
    switch (message.type) {
      case "status":
        handlers.status?.(message.data);
        break;
      case "levels":
        handlers.levels?.(message.data);
        break;
      case "config_changed":
        handlers.configChanged?.(message.data);
        break;
      case "event":
        handlers.event?.(message.data);
        break;
      case "subscribed":
        for (const [topic, entry] of Object.entries(message.data.topics)) {
          // It may have been dropped again since it was asked for
          if (entry.index === undefined || !uses.has(topic)) continue;
          forget(topic);
          indices.set(indexKey(topic, entry.index), topic);
        }
        break;
    }
  }

  function connect(): void {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    const next = open(options.url ?? liveUrl(location.origin));
    next.binaryType = "arraybuffer";
    socket = next;
    openedAt = null;
    // A retry stays "offline" until it gets through, so the pills don't flicker
    if (state !== "offline") setState("connecting");
    next.onopen = () => {
      if (socket !== next) return;
      openedAt = Date.now();
      if (options.key) send({ auth: { key: options.key } });
      sendTopics("subscribe", [...uses.keys()]);
      setState("online");
    };
    next.onmessage = (event: MessageEvent) => {
      if (socket === next) receive(event.data);
    };
    next.onclose = () => {
      if (socket !== next) return;
      socket = null;
      indices.clear();
      setState("offline");
      if (openedAt !== null && Date.now() - openedAt >= STABLE_MS) delay = FIRST_DELAY_MS;
      timer = setTimeout(connect, delay);
      delay = Math.min(delay * 2, MAX_DELAY_MS);
    };
  }

  function disconnect(): void {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    const old = socket;
    socket = null;
    indices.clear();
    old?.close();
  }

  function followVisibility(): void {
    if (visibility.hidden()) {
      disconnect();
      setState("paused");
    } else if (!socket && timer === null) {
      delay = FIRST_DELAY_MS;
      connect();
    }
  }

  return {
    start() {
      if (unwatch) return;
      unwatch = visibility.watch(followVisibility);
      followVisibility();
    },
    stop() {
      unwatch?.();
      unwatch = null;
      disconnect();
      setState("stopped");
    },
    subscribe(topic, frames) {
      let set = uses.get(topic);
      if (!set) {
        set = new Set();
        uses.set(topic, set);
        sendTopics("subscribe", [topic]);
      }
      const use = { frames };
      set.add(use);
      return () => {
        const current = uses.get(topic);
        if (!current?.delete(use) || current.size) return;
        uses.delete(topic);
        forget(topic);
        sendTopics("unsubscribe", [topic]);
      };
    },
  };
}
