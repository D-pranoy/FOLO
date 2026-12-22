import { fileURLToPath } from "node:url";

import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

// The node's policy (CONTENT_SECURITY_POLICY in crates/folo-node/src/server.rs),
// so the end-to-end tests run the build as the node serves it.
const CSP =
  "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; " +
  "connect-src 'self'; font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

const page = (name: string): string => fileURLToPath(new URL(name, import.meta.url));

// `vite build` writes ui/dist, which the node embeds when it is built.
export default defineConfig({
  plugins: [svelte()],
  build: {
    rollupOptions: { input: { index: page("index.html"), gallery: page("gallery.html") } },
  },
  preview: { headers: { "Content-Security-Policy": CSP } },
  test: { include: ["src/**/*.test.ts"] },
});
