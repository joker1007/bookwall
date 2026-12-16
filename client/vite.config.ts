import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import fs from "node:fs";
import path from "node:path";

const pdfjsDir = path.resolve(__dirname, "node_modules/pdfjs-dist");
const { version: pdfjsVersion } = JSON.parse(
  fs.readFileSync(path.join(pdfjsDir, "package.json"), "utf8"),
) as { version: string };

// Serves the CMaps pdfjs fetches by name at runtime. Production caches static
// files as immutable, so the URL has to change with the pdfjs version.
function pdfjsCmaps(): Plugin {
  const srcDir = path.join(pdfjsDir, "cmaps");
  const outDir = `assets/pdfjs-${pdfjsVersion}/cmaps`;
  return {
    name: "pdfjs-cmaps",
    configureServer(server) {
      server.middlewares.use(`${server.config.base}${outDir}`, (req, res, next) => {
        const name = path.basename((req.url ?? "").split("?")[0]);
        fs.readFile(path.join(srcDir, name), (err, data) => {
          if (err) return next();
          res.setHeader("Content-Type", "application/octet-stream");
          res.end(data);
        });
      });
    },
    generateBundle() {
      for (const name of fs.readdirSync(srcDir)) {
        this.emitFile({
          type: "asset",
          fileName: `${outDir}/${name}`,
          source: fs.readFileSync(path.join(srcDir, name)),
        });
      }
    },
  };
}

// Bookwall client is mounted under /ui in production, both dev and prod
// use the same base so relative paths in routes stay consistent.
const apiTarget = process.env.BOOKWALL_API_TARGET ?? "http://localhost:3000";
const devPort = process.env.BOOKWALL_VITE_PORT
  ? Number(process.env.BOOKWALL_VITE_PORT)
  : 5173;

export default defineConfig({
  base: "/ui/",
  plugins: [react(), tailwindcss(), pdfjsCmaps()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  server: {
    host: true,
    port: devPort,
    strictPort: true,
    proxy: {
      "/api": { target: apiTarget, changeOrigin: true },
      "/covers": { target: apiTarget, changeOrigin: true },
      "/opds": { target: apiTarget, changeOrigin: true },
      "/rails": { target: apiTarget, changeOrigin: true },
      "/up": { target: apiTarget, changeOrigin: true },
    },
  },
});
