import { describe, expect, it, vi } from "vitest";

import { ApiError, createClient, NEEDS_ADMIN } from "./client";

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

function setup(response: () => Response, key?: string) {
  const fetch = vi.fn<typeof globalThis.fetch>(async () => response());
  const client = createClient(key ? { fetch, key } : { fetch });
  const sent = () => {
    const [url, init] = fetch.mock.calls[0] ?? [];
    return { url, init: init as RequestInit, headers: init?.headers as Record<string, string> };
  };
  return { client, sent };
}

describe("the fetch client", () => {
  it("authenticates with the session cookie, and with a key when it has one", async () => {
    const cookie = setup(() => json({ status: "ok" }));
    await cookie.client.get("/health");
    expect(cookie.sent().url).toBe("/api/v1/health");
    expect(cookie.sent().init.credentials).toBe("same-origin");
    expect(cookie.sent().headers).toEqual({});

    const keyed = setup(() => json({ status: "ok" }), "folo_c_test");
    await keyed.client.get("/health");
    expect(keyed.sent().headers).toEqual({ Authorization: "Bearer folo_c_test" });
  });

  it("reads the body of a 202, when it has one", async () => {
    const answer = { approved: ["n"], refused: [{ node: "m", code: "other_version" }] };
    const several = setup(() => json(answer, 202));
    expect(await several.client.post("/updates/approve")).toEqual(answer);
    const one = setup(() => new Response(null, { status: 202 }));
    expect(await one.client.post("/updates/check")).toBeUndefined();
  });

  it("sends JSON on every mutating request, with If-Match when asked", async () => {
    const empty = setup(() => json({}));
    await empty.client.post("/zones/{id}/deactivate", { path: { id: "a b/c" } });
    expect(empty.sent().url).toBe("/api/v1/zones/a%20b%2Fc/deactivate");
    expect(empty.sent().headers["Content-Type"]).toBe("application/json");
    expect(empty.sent().init.body).toBeUndefined();

    const body = setup(() => json({}));
    await body.client.post("/zones/{id}/activate", { path: { id: "a" }, body: { take_over: true }, ifMatch: 3 });
    expect(body.sent().init.body).toBe('{"take_over":true}');
    expect(body.sent().headers["If-Match"]).toBe("3");
  });

  it("sends an archive as a zip", async () => {
    const { client, sent } = setup(() => new Response(null, { status: 204 }));
    await client.post("/system/restore", { body: new Blob(["zip"]) });
    expect(sent().headers["Content-Type"]).toBe("application/zip");
  });

  it("builds URLs with queries", () => {
    const { client } = setup(() => json({}));
    expect(client.url("/library/items", {}, { type: "palettes" })).toBe("/api/v1/library/items?type=palettes");
  });

  it("throws the node's error", async () => {
    const error = { code: "revision_mismatch", message: "moved on", details: { revision: 4 } };
    const { client } = setup(() => json({ error }, 412));
    const failure = await client.get("/show").catch((e: unknown) => e);
    expect(failure).toBeInstanceOf(ApiError);
    expect(failure).toMatchObject({ status: 412, ...error });
  });

  it("tells of a 401, but not of a login's own", async () => {
    const { client } = setup(() => json({ error: { code: "unauthorized", message: "a client key is needed" } }, 401));
    client.onunauthorized = vi.fn();
    await expect(client.post("/auth/login", { body: { key: "x" } })).rejects.toMatchObject({ status: 401 });
    expect(client.onunauthorized).not.toHaveBeenCalled();
    await expect(client.get("/show")).rejects.toMatchObject({ status: 401 });
    expect(client.onunauthorized).toHaveBeenCalledOnce();
  });

  it("keeps how long to wait, and says what a scope lacks", async () => {
    const limited = createClient({
      fetch: async () =>
        new Response('{"error":{"code":"too_many_attempts","message":"wait"}}', {
          status: 429,
          headers: { "Content-Type": "application/json", "Retry-After": "8" },
        }),
    });
    await expect(limited.post("/auth/login", { body: { key: "x" } })).rejects.toMatchObject({ retryAfter: 8 });
    const { client } = setup(() => json({ error: { code: "insufficient_scope", message: "no" } }, 403));
    await expect(client.get("/clients")).rejects.toMatchObject({ message: NEEDS_ADMIN, retryAfter: undefined });
  });

  it("reports no answer as status 0", async () => {
    const client = createClient({ fetch: () => Promise.reject(new TypeError("refused")) });
    await expect(client.get("/health")).rejects.toMatchObject({ status: 0, code: "network" });
  });
});
