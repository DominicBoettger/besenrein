import { defineConfig } from "vite";
import { readFileSync } from "node:fs";
const projectName = readFileSync(
  new URL("../PROJECT_NAME", import.meta.url),
  "utf8",
).trim();
export default defineConfig({
  plugins: [
    {
      name: "project-title",
      transformIndexHtml: {
        order: "pre",
        handler: (html) =>
          html.replace(
            "%VITE_PROJECT_TITLE%",
            projectName
              .replaceAll("&", "&amp;")
              .replaceAll("<", "&lt;")
              .replaceAll(">", "&gt;"),
          ),
      },
    },
  ],
  server: { port: 5173, proxy: { "/api": "http://127.0.0.1:18081" } },
  build: { manifest: true },
});
