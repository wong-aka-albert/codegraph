import { defineConfig } from "vite";
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(fileURLToPath(import.meta.url));
const outDir = resolve(root, "dist-mcp");

export default defineConfig({
  build: {
    target: "es2022",
    outDir,
    emptyOutDir: true,
    minify: "esbuild",
    rollupOptions: {
      input: resolve(root, "mcp.html"),
      output: { inlineDynamicImports: true },
    },
  },
  plugins: [{
    name: "codegraph-single-file-micro-view",
    closeBundle() {
      const htmlPath = resolve(outDir, "mcp.html");
      let html = readFileSync(htmlPath, "utf8");
      html = html.replace(/<script type="module" crossorigin src="([^"]+)"><\/script>/, (_tag, source: string) => {
        const script = readFileSync(resolve(outDir, source.replace(/^\.?\/+/, "")), "utf8");
        return `<script type="module">${script.replaceAll("</script>", "<\\/script>")}</script>`;
      });
      html = html.replace(/\s*<link rel="modulepreload"[^>]*>/g, "");
      const destination = resolve(root, "../crates/codegraph-mcp/src/micro_view.html");
      writeFileSync(destination, html);
      rmSync(outDir, { recursive: true, force: true });
    },
  }],
});
