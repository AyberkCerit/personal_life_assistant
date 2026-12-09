import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// Uses apps/desktop's node_modules (symlinked by run.sh) and its editor code through $lib.
export default defineConfig({
  plugins: [svelte()],
  resolve: { alias: { $lib: new URL("../../../apps/desktop/src/lib", import.meta.url).pathname } },
  server: { port: 5174, strictPort: true, host: "0.0.0.0", fs: { allow: ["../../.."] } },
  clearScreen: false,
});
