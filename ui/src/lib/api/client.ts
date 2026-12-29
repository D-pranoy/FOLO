// The fetch client of the client API (docs/specs/client-api.md), typed by the
// generated contract. A browser on the node authenticates with its session
// cookie (loopback needs nothing); other programs give a client key.

import type { paths } from "./schema";

export const API_BASE = "/api/v1";
const TIMEOUT_MS = 30_000;

export type Method = "get" | "put" | "post" | "delete";

type PathsWith<M extends Method> = {
  [P in keyof paths]: paths[P][M] extends undefined ? never : P;
}[keyof paths];

type Operation<P extends keyof paths, M extends Method> = NonNullable<paths[P][M]>;

type PathParams<P extends string> = P extends `${string}{${infer Name}}${infer Rest}`
  ? Name | (Rest extends string ? PathParams<Rest> : never)
  : never;

type Json<T> = T extends { content: { "application/json": infer B } } ? B : never;

type RequestBody<Op> = Op extends { requestBody?: infer R } ? Json<NonNullable<R>> : never;

type Success<Op> = Op extends { responses: infer R }
  ? 200 extends keyof R
    ? Content<R[200]>
    : 201 extends keyof R
      ? Content<R[201]>
      : 202 extends keyof R
        ? Content<R[202]>
        : undefined
  : never;

type Content<R> = R extends { content: Record<string, infer B> } ? B : undefined;

export interface RequestOptions {
  query?: Record<string, string | number | boolean | undefined>;
  /** `If-Match`: the revision the writer last saw. */
  ifMatch?: number;
  /** Zero for no limit (large uploads and downloads). */
  timeoutMs?: number;
  signal?: AbortSignal;
}

type Options<P extends string, B> = RequestOptions &
  ([PathParams<P>] extends [never] ? { path?: never } : { path: Record<PathParams<P>, string> }) &
  ([B] extends [never] ? { body?: Blob } : { body?: B | Blob });

type Args<P extends string, B> = [PathParams<P>] extends [never] ? [options?: Options<P, B>] : [options: Options<P, B>];

/** An answer that isn't a success, or no answer at all (`status` 0). */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly details: Record<string, unknown> = {},
    /** `Retry-After`: seconds until another request is worth sending. */
    readonly retryAfter?: number,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

/** Said in place of the node's own words wherever a request is refused for its key's scope. */
export const NEEDS_ADMIN = "This needs admin access, and this device has everyday access only.";

export interface ClientOptions {
  /** Scheme and host of another node; empty for the page's own. */
  origin?: string;
  key?: string;
  fetch?: typeof fetch;
}

export interface Client {
  /** What it was made with, for the live channel to use too. */
  readonly origin: string;
  readonly key: string | undefined;
  /** Called on every 401 but a login's own: the session has ended, or there never was one. */
  onunauthorized?: () => void;
  /** Called when a request is refused for the key's scope. */
  onrefused?: () => void;
  get<P extends PathsWith<"get">>(
    path: P,
    ...args: Args<P, RequestBody<Operation<P, "get">>>
  ): Promise<Success<Operation<P, "get">>>;
  put<P extends PathsWith<"put">>(
    path: P,
    ...args: Args<P, RequestBody<Operation<P, "put">>>
  ): Promise<Success<Operation<P, "put">>>;
  post<P extends PathsWith<"post">>(
    path: P,
    // The node fills in what a new item leaves out
    ...args: Args<P, Partial<RequestBody<Operation<P, "post">>>>
  ): Promise<Success<Operation<P, "post">>>;
  delete<P extends PathsWith<"delete">>(
    path: P,
    ...args: Args<P, RequestBody<Operation<P, "delete">>>
  ): Promise<Success<Operation<P, "delete">>>;
  /** The URL of a resource, for an `<img>` or a download link. */
  url(path: keyof paths, params?: Record<string, string>, query?: RequestOptions["query"]): string;
}

export function createClient(options: ClientOptions = {}): Client {
  const origin = options.origin ?? "";
  const send = options.fetch ?? ((input, init) => fetch(input, init));

  function url(path: string, params: Record<string, string> = {}, query: RequestOptions["query"] = {}): string {
    const filled = path.replace(/\{([^}]+)\}/g, (_, name: string) => encodeURIComponent(params[name] ?? ""));
    const search = new URLSearchParams();
    for (const [name, value] of Object.entries(query)) if (value !== undefined) search.set(name, String(value));
    const text = search.toString();
    return `${origin}${API_BASE}${filled}${text ? `?${text}` : ""}`;
  }

  async function request(
    method: Method,
    path: string,
    given: RequestOptions & { path?: Record<string, string>; body?: unknown } = {},
  ): Promise<unknown> {
    const headers: Record<string, string> = {};
    const init: RequestInit = { method: method.toUpperCase(), headers, credentials: "same-origin" };
    if (options.key) headers["Authorization"] = `Bearer ${options.key}`;
    if (given.ifMatch !== undefined) headers["If-Match"] = String(given.ifMatch);
    if (given.body instanceof Blob) {
      // A pack or a backup
      headers["Content-Type"] = "application/zip";
      init.body = given.body;
    } else if (method !== "get") {
      // The node asks for it on every mutating request, empty ones too
      headers["Content-Type"] = "application/json";
      if (given.body !== undefined) init.body = JSON.stringify(given.body);
    }
    const limit = given.timeoutMs ?? TIMEOUT_MS;
    const signals = [given.signal, limit > 0 ? AbortSignal.timeout(limit) : undefined].filter((s) => s !== undefined);
    if (signals.length) init.signal = AbortSignal.any(signals);

    let response: Response;
    let body: unknown;
    try {
      response = await send(url(path, given.path, given.query), init);
      const type = response.headers.get("Content-Type") ?? "";
      if (type.includes("json")) body = await response.json();
      else if (response.status === 204 || response.status === 202) body = undefined;
      else body = await response.blob();
    } catch (cause) {
      throw new ApiError(0, "network", cause instanceof Error ? cause.message : String(cause));
    }
    if (!response.ok) {
      const error = (body as { error?: { code?: string; message?: string; details?: Record<string, unknown> } }).error;
      if (response.status === 401 && !path.startsWith("/auth/login")) client.onunauthorized?.();
      if (error?.code === "insufficient_scope") client.onrefused?.();
      const retryAfter = Number(response.headers.get("Retry-After") ?? NaN);
      throw new ApiError(
        response.status,
        error?.code ?? "http",
        error?.code === "insufficient_scope"
          ? NEEDS_ADMIN
          : (error?.message ?? `${response.status} ${response.statusText}`),
        error?.details,
        Number.isFinite(retryAfter) ? retryAfter : undefined,
      );
    }
    return body;
  }

  const method =
    (name: Method) =>
    (path: string, ...args: unknown[]) =>
      request(name, path, args[0] as Parameters<typeof request>[2]);

  const client = {
    origin,
    key: options.key,
    get: method("get"),
    put: method("put"),
    post: method("post"),
    delete: method("delete"),
    url,
  } as Client;
  return client;
}
