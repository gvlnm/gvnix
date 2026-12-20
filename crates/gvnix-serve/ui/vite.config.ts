import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Served by `gvnix serve` at / (crates/gvnix-serve/build.rs embeds dist/ at build time).
// The server sends a strict CSP: no inline scripts, nothing from other sites.
// `npm run dev` proxies the API to a local `gvnix serve --address 127.0.0.1:8090`.
export default defineConfig({
  base: "/",
  plugins: [react()],
  build: { outDir: "dist", emptyOutDir: true, sourcemap: false, modulePreload: { polyfill: false } },
  server: { proxy: { "/api": { target: "http://127.0.0.1:8090", changeOrigin: true } } },
});
