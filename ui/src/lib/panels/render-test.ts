// Renders a panel to HTML for a unit test: what it shows for some live data,
// without a browser. What a press does is the end-to-end tests' part.
import { readable } from "svelte/store";
import { render } from "svelte/server";
import type { Component } from "svelte";

import type { LiveStatus } from "../api/types";
import type { Session } from "../stores/session";

export function html<P extends Record<string, unknown>>(component: Component<P>, props: P): string {
  // Svelte marks its blocks with comments
  return render(component, { props }).body.replace(/<!--.*?-->/g, "");
}

/** The text alone, one space between pieces. */
export const words = (markup: string): string =>
  markup
    .replace(/<[^>]*>/g, " ")
    .replace(/\s+/g, " ")
    .trim();

/** A session that only has this live status. */
export const sessionWith = (status: Partial<LiveStatus> | null): Session =>
  ({
    live: readable({
      state: status ? "online" : "retrying",
      status: status && { sources: {}, zones: {}, providers: {}, ...status },
      levels: {},
    }),
    subscribe: () => () => undefined,
  }) as unknown as Session;
