import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  test: {
    globals: true,
    environment: "jsdom",
    setupFiles: ["./src/tests/setup.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
    // The dialog plugin is a Tauri API module: the services import it and the
    // tests mock it. Externalised node_modules deps are not rewritten for
    // non-test importers, so the mock only reached the test file's own import
    // and every conversion silently aborted at the (fake) save dialog with a
    // `null` destination. Inlining makes ONE module identity for all importers.
    server: { deps: { inline: ["@tauri-apps/plugin-dialog"] } },
  },
});
