/**
 * UI end-to-end tests (TRD 1.4 section 2.1; DEF-12, D-10 amended by D-115).
 *
 * Playwright drives the real frontend in Chromium against the Vite dev
 * server, with the Tauri backend replaced by a fake (`e2e/fakeBackend.ts`).
 * These tests cover user flows through the interface; the Rust pipeline is
 * covered by `cargo test`. Nothing here contacts a network service: the
 * browser loads only the local dev server.
 */
import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "e2e",
  testMatch: /.*\.e2e\.ts$/,
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  timeout: 30_000,
  use: {
    baseURL: "http://localhost:1420",
    trace: "off",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  webServer: {
    command: "npx vite --port 1420 --strictPort",
    url: "http://localhost:1420",
    reuseExistingServer: true,
    timeout: 60_000,
  },
});
