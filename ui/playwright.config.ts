import { defineConfig, devices } from "@playwright/test";

const port = 4319;

export default defineConfig({
  testDir: "e2e",
  outputDir: "test-results",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  reporter: process.env.CI ? "github" : "list",
  use: { baseURL: `http://127.0.0.1:${port}` },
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
