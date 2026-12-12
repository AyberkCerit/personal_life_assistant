/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { readFileSync } from "node:fs";

const version: string = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8")).version;

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  // the "Report" e-mail draft names the version (src/lib/report.ts)
  define: { __APP_VERSION__: JSON.stringify(version) },
  // TAURI_ENV_PLATFORM (android, windows, …) picks the window layout at start (src/lib/platform.ts)
  envPrefix: ["VITE_", "TAURI_ENV_"],
  server: { port: 5173, strictPort: true },
  // css: true so `?raw` imports of stylesheets return their text (theme tests).
  test: { environment: "node", include: ["src/**/*.test.ts", "scripts/**/*.test.mjs"], css: true },
});
