import { createHash } from "node:crypto";
import { fileURLToPath } from "node:url";

import { defineConfig, devices } from "@playwright/test";

// Every checkout serves its own build on its own port, so that two checkouts on
// one machine can't test each other's. FOLO_E2E_PORT picks one by hand.
const checkout = fileURLToPath(new URL(".", import.meta.url));
const ownPort = 20_000 + (createHash("sha256").update(checkout).digest().readUInt32BE(0) % 10_000);
const port = Number(process.env.FOLO_E2E_PORT || ownPort);
if (!Number.isInteger(port) || port < 1 || port > 65_535) {
  throw new Error(`FOLO_E2E_PORT is not a port: ${process.env.FOLO_E2E_PORT}`);
}

// The tests are about the page behind the first run; first-run.spec.ts starts without this
const setUp = {
  name: "folo.wizards",
  value: JSON.stringify({
    controller: { done: ["warning"], closed: true },
    source: { done: ["warning"], closed: true },
  }),
};

export default defineConfig({
  testDir: "e2e",
  outputDir: "test-results",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  // For a whole test; each expectation keeps its own 5 s. CI's WebKit is several times slower
  timeout: process.env.CI ? 60_000 : 30_000,
  reporter: process.env.CI ? "github" : "list",
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    storageState: { cookies: [], origins: [{ origin: `http://127.0.0.1:${port}`, localStorage: [setUp] }] },
  },
  // The production build, served with the node's Content Security Policy
  webServer: {
    command: `npm run build && npx vite preview --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}/gallery.html`,
    reuseExistingServer: false,
    // The build comes first, which a busy machine does slowly
    timeout: 240_000,
  },
  projects: [
    { name: "desktop-chromium", use: { ...devices["Desktop Chrome"], viewport: { width: 1280, height: 800 } } },
    { name: "tablet-webkit", use: { ...devices["iPad (gen 7)"] } },
    { name: "phone-chromium", use: { ...devices["Pixel 7"] } },
    { name: "phone-webkit", use: { ...devices["iPhone 13"] } },
  ],
});
