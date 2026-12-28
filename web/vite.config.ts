import { defineConfig } from "vitest/config";

const target = process.env.AUTO_PROXY || "http://127.0.0.1:8080";

export default defineConfig({
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
  server: {
    proxy: {
      "/api": target,
    },
  },
  preview: {
    proxy: {
      "/api": target,
    },
  },
  test: {
    environment: "node",
  },
});
