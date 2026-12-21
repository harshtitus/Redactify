import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri drives this dev server. The port is fixed because tauri.conf.json's
// `devUrl` points at it, and `strictPort` makes a port clash fail loudly rather
// than silently moving the server somewhere Tauri is not looking.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      // Not frontend source. Watching the 32,000 files of `.venv` blocks the
      // first page load for over a minute, which fails the end-to-end tests.
      ignored: ["**/src-tauri/**", "**/.venv/**"],
    },
  },
  build: {
    // Tauri ships its own runtime; targeting a modern browser keeps the bundle
    // small and avoids unnecessary transpilation.
    target: "es2022",
    minify: "esbuild",
    sourcemap: false,
    outDir: "dist",
    emptyOutDir: true,
  },
});
