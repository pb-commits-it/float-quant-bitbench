import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";
import * as esbuild from "esbuild";

const WEB_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(WEB_DIR, "..");
const DIST_DIR = path.join(WEB_DIR, "dist");
const WASM_PATH = path.join(REPO_ROOT, "dist", "bitbench.wasm");

if (!fs.existsSync(WASM_PATH)) {
  throw new Error(`Missing WASM binary at ${WASM_PATH}; run ./scripts/build_wasm.sh first`);
}

fs.rmSync(DIST_DIR, { recursive: true, force: true });
fs.mkdirSync(path.join(DIST_DIR, "assets", "fonts"), { recursive: true });
fs.mkdirSync(path.join(DIST_DIR, "styles"), { recursive: true });

// 1. Bundle TypeScript application (0 external runtime JS deps)
await esbuild.build({
  entryPoints: [path.join(WEB_DIR, "src", "app.ts")],
  outfile: path.join(DIST_DIR, "app.js"),
  bundle: true,
  minify: true,
  sourcemap: true,
  format: "iife",
  target: ["es2022"],
  legalComments: "none",
});

// Also emit ESM url_state bundle for Node unit tests
await esbuild.build({
  entryPoints: [path.join(WEB_DIR, "src", "url_state.ts")],
  outfile: path.join(DIST_DIR, "url_state.mjs"),
  bundle: true,
  format: "esm",
  target: ["es2022"],
  legalComments: "none",
});

// 2. Embed standalone .wasm in a same-origin static JS module (CSP connect-src 'none')
const wasmBuf = fs.readFileSync(WASM_PATH);
const wasmB64 = wasmBuf.toString("base64");
const rawGzip = zlib.gzipSync(wasmBuf, { level: 9 }).length;
const rawBrotli = zlib.brotliCompressSync(wasmBuf, {
  params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 11 },
}).length;

function makeWasmJs(meta) {
  return `window.__BITBENCH_WASM_META__=${JSON.stringify(meta)};window.__BITBENCH_WASM_B64__="${wasmB64}";\n`;
}

const probeJs = Buffer.from(
  makeWasmJs({
    wasmRawBytes: wasmBuf.length,
    wasmRawGzipBytes: rawGzip,
    wasmRawBrotliBytes: rawBrotli,
    embeddedJsBytes: wasmB64.length + 180,
    embeddedJsGzipBytes: rawGzip + 4000,
    embeddedJsBrotliBytes: rawBrotli + 3000,
  }),
  "utf8"
);
const finalMeta = {
  wasmRawBytes: wasmBuf.length,
  wasmRawGzipBytes: rawGzip,
  wasmRawBrotliBytes: rawBrotli,
  embeddedJsBytes: probeJs.length,
  embeddedJsGzipBytes: zlib.gzipSync(probeJs, { level: 9 }).length,
  embeddedJsBrotliBytes: zlib.brotliCompressSync(probeJs, {
    params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 11 },
  }).length,
};
// Stabilize embeddedJsBytes after serializing finalMeta
const stableJs = makeWasmJs(finalMeta);
const stableBuf = Buffer.from(stableJs, "utf8");
finalMeta.embeddedJsBytes = stableBuf.length;
finalMeta.embeddedJsGzipBytes = zlib.gzipSync(stableBuf, { level: 9 }).length;
finalMeta.embeddedJsBrotliBytes = zlib.brotliCompressSync(stableBuf, {
  params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 11 },
}).length;

const wasmJsText = makeWasmJs(finalMeta);
const wasmJsPath = path.join(DIST_DIR, "bitbench-wasm.js");
fs.writeFileSync(wasmJsPath, wasmJsText, "utf8");

// 3. Copy static HTML, CSS, favicon, and bundled local OFL WOFF2 fonts
fs.copyFileSync(path.join(WEB_DIR, "index.html"), path.join(DIST_DIR, "index.html"));
fs.copyFileSync(path.join(WEB_DIR, "favicon.svg"), path.join(DIST_DIR, "favicon.svg"));
for (const css of ["atlas-tokens.css", "instrument.css"]) {
  fs.copyFileSync(path.join(WEB_DIR, "styles", css), path.join(DIST_DIR, "styles", css));
}
for (const f of fs.readdirSync(path.join(WEB_DIR, "assets", "fonts"))) {
  if (f.endsWith(".woff2") || f.endsWith(".txt")) {
    fs.copyFileSync(
      path.join(WEB_DIR, "assets", "fonts", f),
      path.join(DIST_DIR, "assets", "fonts", f)
    );
  }
}

// 4. Write honest bundle metrics JSON
const appJsBuf = fs.readFileSync(path.join(DIST_DIR, "app.js"));
const tokensCssBuf = fs.readFileSync(path.join(DIST_DIR, "styles", "atlas-tokens.css"));
const instrCssBuf = fs.readFileSync(path.join(DIST_DIR, "styles", "instrument.css"));
const htmlBuf = fs.readFileSync(path.join(DIST_DIR, "index.html"));

const metrics = {
  ...finalMeta,
  wasmRawKiB: Number((wasmBuf.length / 1024).toFixed(2)),
  embeddedJsKiB: Number((finalMeta.embeddedJsBytes / 1024).toFixed(2)),
  appJsBytes: appJsBuf.length,
  appJsGzipBytes: zlib.gzipSync(appJsBuf, { level: 9 }).length,
  cssBytes: tokensCssBuf.length + instrCssBuf.length,
  htmlBytes: htmlBuf.length,
};
fs.writeFileSync(path.join(DIST_DIR, "bundle-metrics.json"), JSON.stringify(metrics, null, 2) + "\n");
console.log("web build complete:", JSON.stringify(metrics, null, 2));
