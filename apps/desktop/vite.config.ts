import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const require = createRequire(import.meta.url);
const pdfPackage = dirname(require.resolve("pdfjs-dist/package.json"));
const pdfFolders = ["cmaps", "standard_fonts", "wasm"] as const;

export default defineConfig({
  plugins: [react(), tailwindcss(), {
    name: "researchos-xterm-frozen-prototype",
    enforce: "pre",
    transform(code, id) {
      if (!id.replaceAll("\\", "/").endsWith("/@xterm/xterm/lib/xterm.mjs")) return;
      // xterm 6.0.0 assigns a KeyCode method inherited from the frozen Object prototype.
      const fixed = code.replace(/\b(\w+)\.toString=(\w+);(?=function \w+\(\w+\)\{return \w+\.strToKeyCode)/,
        'Object.defineProperty($1,"toString",{value:$2,writable:true,configurable:true,enumerable:true});');
      return fixed === code ? undefined : fixed;
    },
  }, {
    name: "researchos-pdf-assets",
    generateBundle() {
      for (const folder of pdfFolders) {
        for (const file of readdirSync(join(pdfPackage, folder))) {
          if (folder === "wasm" && !file.endsWith("_nowasm_fallback.js") && !file.startsWith("LICENSE")) continue;
          this.emitFile({ type: "asset", fileName: `pdfjs/${folder}/${file}`, source: readFileSync(join(pdfPackage, folder, file)) });
        }
      }
    },
    configureServer(server) {
      server.middlewares.use("/pdfjs", (req, res, next) => {
        const match = /^\/(cmaps|standard_fonts|wasm)\/([\w.-]+)$/.exec(req.url ?? "");
        if (!match || !match[1] || !match[2] || match[2] === "." || match[2] === "..") return next();
        try {
          const data = readFileSync(join(pdfPackage, match[1], match[2]));
          if (match[2].endsWith(".js")) res.setHeader("Content-Type", "text/javascript");
          res.end(data);
        } catch { next(); }
      });
    },
  }],
  clearScreen: false,
  envPrefix: ["VITE_", "TAURI_ENV_"],
  server: { port: 5173, strictPort: true },
  optimizeDeps: { exclude: ["@xterm/xterm", "@xterm/addon-fit"] },
  build: { target: ["chrome105", "es2022"], outDir: "dist", emptyOutDir: true },
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: ["src/test-setup.ts"],
    css: false,
  },
});
