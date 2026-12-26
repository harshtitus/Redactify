// ESLint 9 flat config (spec §38: `npm run lint` must work; §40: linting is a
// phase gate). TypeScript-aware rules for src/, browser globals for the
// webview, node globals for config files at the root.
import js from "@eslint/js";
import globals from "globals";
import tseslint from "typescript-eslint";

export default tseslint.config(
  {
    ignores: [
      "dist/**",
      "node_modules/**",
      "src-tauri/target/**",
      "src-tauri/gen/**",
      "src-tauri/capabilities/**",
      ".venv/**",
      "Archive/**",
      "coverage/**",
      "test-data/**",
      "skills/**",
      "tools/**",
      "out_review/**",
      "_site/**",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ["src/**/*.{ts,tsx}"],
    languageOptions: {
      globals: globals.browser,
    },
    rules: {
      "@typescript-eslint/no-unused-vars": [
        "error",
        { argsIgnorePattern: "^_", varsIgnorePattern: "^_" },
      ],
      "@typescript-eslint/no-explicit-any": "error",
      "no-console": "error",
    },
  },
  {
    // Root-level config files: Vite/Vitest configs and the ESLint config
    // itself run under Node, so they need Node globals.
    files: ["*.{js,mjs,cjs}", "*.ts"],
    languageOptions: {
      globals: globals.node,
    },
  },
  {
    // Node script whose page.evaluate callbacks run in the browser.
    files: ["docs/assets/source/*.mjs"],
    languageOptions: {
      globals: { ...globals.node, ...globals.browser },
    },
  },
  {
    files: ["src/tests/**/*.{ts,tsx}", "**/*.test.{ts,tsx}"],
    rules: {
      "no-console": "off",
    },
  },
);
