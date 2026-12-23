import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { performance } from "node:perf_hooks";

const wasmPath = path.resolve(process.argv[2] || "dist/bitbench.wasm");
const outPath = path.resolve(process.argv[3] || "dist/bench.json");

if (!fs.existsSync(wasmPath)) {
  throw new Error(`Missing WASM binary at ${wasmPath}; run ./scripts/build_wasm.sh first`);
}

const optBytes = fs.readFileSync(wasmPath);
const gzipBytes = zlib.gzipSync(optBytes, { level: 9 });
const brotliBytes = zlib.brotliCompressSync(optBytes, {
  params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 11 },
});

const coldTimes = [];
let inst;
for (let i = 0; i < 30; i++) {
  const t0 = performance.now();
  const res = await WebAssembly.instantiate(optBytes, {});
  coldTimes.push(performance.now() - t0);
  inst = res.instance;
}
coldTimes.sort((a, b) => a - b);

const ex = inst.exports;
function measure(iters, fn) {
  const times = [];
  for (let i = 0; i < iters; i++) {
    const t0 = performance.now();
    fn();
    times.push(performance.now() - t0);
  }
  times.sort((a, b) => a - b);
  return {
    n: iters,
    p50_ms: Number(times[Math.floor(times.length * 0.5)].toFixed(4)),
    p95_ms: Number(times[Math.floor(times.length * 0.95)].toFixed(4)),
  };
}

const report = {
  cpu: os.cpus()[0]?.model || "unknown CPU",
  gpu: "not measured (CPU only)",
  node_version: process.version,
  wasm_opt_bytes: optBytes.length,
  wasm_opt_kib: Number((optBytes.length / 1024).toFixed(2)),
  wasm_gzip_bytes: gzipBytes.length,
  wasm_brotli_bytes: brotliBytes.length,
  wasm_imports_count: WebAssembly.Module.imports(await WebAssembly.compile(optBytes)).length,
  cold_instantiate: {
    n: coldTimes.length,
    p50_ms: Number(coldTimes[Math.floor(coldTimes.length * 0.5)].toFixed(4)),
    p95_ms: Number(coldTimes[Math.floor(coldTimes.length * 0.95)].toFixed(4)),
  },
  decode_fp64_min_subnormal_1076chars: measure(200, () => ex.bitbench_decode_scalar(0, 1, 0)),
  q4k_outlier_quant_dequant_256w: measure(200, () => ex.bitbench_q4k_outlier_demo(24.0, 0)),
  fp8_dot256_5acc: measure(200, () => ex.bitbench_fp8_dot256(4, 42)),
};

fs.mkdirSync(path.dirname(outPath), { recursive: true });
fs.writeFileSync(outPath, JSON.stringify(report, null, 2) + "\n");
console.log(JSON.stringify(report, null, 2));
