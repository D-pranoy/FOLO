// A node for tests: canned answers over a fake fetch, and a record of what was sent.

import { createClient } from "../api/client";

export interface Sent {
  method: string;
  path: string;
  body: unknown;
}

export type Answer = (sent: Sent) => unknown;

/** `routes` maps "METHOD /path" to an answer; a `Response` is passed through, anything else is JSON. */
export function mockNode(routes: Record<string, Answer>) {
  const sent: Sent[] = [];
  const fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const request: Sent = {
      method: init?.method ?? "GET",
      path: String(input).replace(/^\/api\/v1/, ""),
      body: typeof init?.body === "string" ? JSON.parse(init.body) : undefined,
    };
    sent.push(request);
    const route = routes[`${request.method} ${request.path}`];
    const answer = route ? route(request) : Response.json({ error: { code: "not_found" } }, { status: 404 });
    return answer instanceof Response ? answer : Response.json(answer);
  };
  return { sent, client: createClient({ fetch }) };
}
