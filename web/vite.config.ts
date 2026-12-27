import { fileURLToPath, URL } from "node:url";
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";
import tailwindcss from "@tailwindcss/vite";
import { tanstackRouter } from "@tanstack/router-plugin/vite";

export default defineConfig({
  plugins: [
    tanstackRouter({
      target: "solid",
      autoCodeSplitting: true,
      routesDirectory: "./src/routes",
      generatedRouteTree: "./src/generated/routeTree.gen.ts",
      indexToken: "page",
      routeToken: "layout",
      routeFileIgnorePattern:
        "^(?!(page\\.tsx|layout\\.tsx|__root\\.tsx|_.+\\.tsx|\\$.*\\.tsx)$).*\\.(ts|tsx)$",
    }),
    solid(),
    tailwindcss(),
  ],
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  server: {
    host: "0.0.0.0",
    port: 5173,
    allowedHosts: true,
    proxy: {
      "/api": "http://127.0.0.1:8080",
      "/mcp": "http://127.0.0.1:8080",
      "/health": "http://127.0.0.1:8080",
    },
  },
});
