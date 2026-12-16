import { defineConfig } from "vite";

const target = "http://127.0.0.1:4200";
export default defineConfig({
  build: { rollupOptions: { input: ["index.html", "bench.html"] } },
  server: {
    proxy: {
      "/api": target,
      "/ws": { target, ws: true },
      "/p/": target,
      "^/f/[^/]+/submit$": target,
    },
  },
});
