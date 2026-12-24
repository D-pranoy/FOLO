// A node for the parity tests: it keeps what it is sent, and its live channel
// says what the test wants it to.
import { readFileSync } from "node:fs";

import type { Page, WebSocketRoute } from "@playwright/test";

import { settled } from "../src/lib/logic/node-rules";

/* eslint-disable @typescript-eslint/no-explicit-any -- documents as JSON; the page checks their types */

const read = (path: string): any => JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));
const item = (path: string): object => ({ item: read(`../../packs/folo/core/${path}.json`) });

export interface Sent {
  method: string;
  path: string;
  body: any;
}

export interface Answer {
  status?: number;
  json?: unknown;
}

export interface Options {
  /** Changes the state before the page loads. */
  tweak?: (state: any) => void;
  /** Answers a request before the node does. */
  answer?: (sent: Sent) => Answer | undefined;
}

export async function parityNode(page: Page, { tweak, answer }: Options = {}) {
  const now = read("./fixtures/state.json");
  tweak?.(now);
  const sent: Sent[] = [];
  const sockets: WebSocketRoute[] = [];
  let status: object | null = { sources: {}, zones: {}, providers: {} };

  const lists: Record<string, [document: string, key: string]> = {
    zones: ["zones", "zones"],
    providers: ["providers", "providers"],
    sources: ["sources", "sources"],
  };

  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname.replace("/api/v1", "");
    const method = request.method();
    const body: any = request.postData() ? request.postDataJSON() : undefined;
    if (method !== "GET") sent.push({ method, path, body });
    const own = answer?.({ method, path, body });
    if (own) return route.fulfill({ status: own.status ?? 200, json: own.json ?? {} });
    if (path === "/state") return route.fulfill({ json: now });
    if (path === "/show" && method === "PUT") {
      // The numbers as the node keeps them (its rules, held to its corpus by the unit tests)
      for (const scene of body.scenes as any[]) {
        for (const layer of Object.values(scene.layers_by_role).flat() as any[]) {
          const effect = now.effects.find((e: any) => e.id === layer.effect.id);
          layer.params = settled(effect?.params_schema, layer.params);
        }
      }
      now.show = { ...body, revision: now.show.revision + 1 };
      return route.fulfill({ json: now.show });
    }
    const [, list = "", id] = path.split("/");
    const known = lists[list];
    if (known && path.split("/").length <= 3) {
      const document = now[known[0]];
      const items: any[] = document[known[1]];
      const at = items.findIndex((i) => i.id === id);
      if (method === "PUT") {
        if (at >= 0) items[at] = body;
        else items.push(body);
        document.revision++;
        return route.fulfill({ json: body });
      }
      if (id === undefined) return route.fulfill({ json: document });
      if (at >= 0) return route.fulfill({ json: items[at] });
    }
    if (path === "/sources/local") {
      const audio = { device: "default", app: "", app_mode: "only", gain: 0, auto_level: false };
      const inputs = { audio, media: { enabled: true }, screens: [] };
      return route.fulfill({ json: { id: "local", name: "This computer", inputs } });
    }
    if (path === "/library/items") {
      const type = url.searchParams.get("type");
      if (type === "palettes") return route.fulfill({ json: [item("palettes/ocean"), item("palettes/deep-night")] });
      if (type === "reactions") {
        return route.fulfill({ json: [item("reactions/bass-strobe"), item("reactions/vu-meter")] });
      }
      return route.fulfill({ json: [] });
    }
    if (path.endsWith("/test")) return route.fulfill({ status: 202, body: "" });
    if (method === "POST") return route.fulfill({ json: {} });
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not here" } } });
  });

  await page.routeWebSocket("**/api/v1/live", (ws) => {
    sockets.push(ws);
    if (status) ws.send(JSON.stringify({ type: "status", data: status }));
  });

  return {
    state: now,
    sent,
    zone: () => now.zones.zones[0],
    /** The layers of the scene that plays, bottom first. */
    layers: () => now.show.scenes[0].layers_by_role["strip.main"] as any[],
    /** What the live channel says from now on. */
    live(data: object): void {
      status = { sources: {}, zones: {}, providers: {}, ...data };
      for (const ws of sockets) ws.send(JSON.stringify({ type: "status", data: status }));
    },
    /** A document changed on the node: another page's edit, already in `state`. */
    changed(document: "zones" | "show" | "providers" | "sources"): void {
      const data = { document, revision: ++now[document].revision };
      for (const ws of sockets) ws.send(JSON.stringify({ type: "config_changed", data }));
    },
    /** The levels of the strip's layers: [dB, value, average]. */
    levels(layers: Record<string, number[]>): void {
      const data = { source: "local", surface: now.zones.zones[0].surfaces[0].id, layers };
      for (const ws of sockets) ws.send(JSON.stringify({ type: "levels", data }));
    },
    /** The live channel goes away, and stays away. */
    async drop(): Promise<void> {
      await page.routeWebSocket("**/api/v1/live", (ws) => ws.close());
      for (const ws of sockets.splice(0)) await ws.close();
    },
  };
}

/** The page's errors, to be empty at the end. */
export function problemsOf(page: Page): string[] {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  return problems;
}
