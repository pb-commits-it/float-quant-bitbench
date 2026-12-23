import fs from "node:fs";
import path from "node:path";

const wasmPath = process.argv[2] || path.resolve("dist/bitbench.wasm");
const outPath = process.argv[3] || path.resolve("dist/wasm-oracle-capture.json");

const bytes = fs.readFileSync(wasmPath);
const { instance } = await WebAssembly.instantiate(bytes, {});
const ex = instance.exports;
const dec = new TextDecoder("utf-8");

function readJson(rc) {
  if (rc <= 0) throw new Error(`WASM rc=${rc}`);
  const ptr = ex.bitbench_out_buf_ptr();
  return JSON.parse(dec.decode(new Uint8Array(ex.memory.buffer, ptr, rc)));
}

const CASES = [
  { fmt: "fp64", id: 0, bits: 0x3fd3333333333334n }, // 0.1 + 0.2
  { fmt: "fp64", id: 0, bits: 0x0000000000000001n }, // 2^-1074 (1,076 chars)
  { fmt: "fp64", id: 0, bits: 0x8000000000000001n }, // -2^-1074 (1,077 chars)
  { fmt: "fp32", id: 1, bits: 0x00000001n },         // 2^-149 (151 chars)
  { fmt: "fp16", id: 2, bits: 0x7bffn },             // 65504
  { fmt: "bf16", id: 3, bits: 0x3f80n },             // 1.0
  { fmt: "e4m3", id: 4, bits: 0x7en },               // 448
  { fmt: "e4m3", id: 4, bits: 0x7fn },               // NaN
  { fmt: "e5m2", id: 5, bits: 0x7bn },               // 57344
  { fmt: "mxfp4", id: 6, bits: 0xff2n },             // E8M0=0xFF NaN
  { fmt: "mxfp4", id: 6, bits: 0x825n },             // scaled valid E2M1
  { fmt: "posit16", id: 7, bits: 0x0001n },          // minpos 2^-28
  { fmt: "posit16", id: 7, bits: 0x8000n },          // NaR
];

const scalars = CASES.map((c) => {
  const lo = Number(c.bits & 0xffff_ffffn) >>> 0;
  const hi = Number((c.bits >> 32n) & 0xffff_ffffn) >>> 0;
  const res = readJson(ex.bitbench_decode_scalar(c.id, lo, hi));
  return {
    fmt: c.fmt,
    raw_hex: res.raw_bits_hex,
    category: res.category,
    exact_decimal: res.exact_decimal,
    prev_bits: res.prev_ulp_bits,
    next_bits: res.next_ulp_bits,
    ulp_raw: res.ulp_distance_f64 === null ? "null" : String(res.ulp_distance_f64),
  };
});

// Golden 144-byte Q4_K block
const rawQ4k = new Uint8Array(144);
rawQ4k[0] = 0x00; rawQ4k[1] = 0x38;
rawQ4k[2] = 0x00; rawQ4k[3] = 0x34;
rawQ4k.set([0x41, 0x85, 0xd1, 0xff, 0x40, 0x83, 0xd5, 0xed, 0xd3, 0x95, 0x72, 0xde], 4);
rawQ4k[16] = 0xb4;
rawQ4k[16 + 64] = 0x97;
rawQ4k[16 + 127] = 0xf0;
new Uint8Array(ex.memory.buffer, ex.bitbench_in_buf_ptr(), 144).set(rawQ4k);
const q4k = readJson(ex.bitbench_q4k_inspect(144));

const dot256 = [
  { fmt: "e4m3", id: 4 },
  { fmt: "e5m2", id: 5 },
].map(({ fmt, id }) => ({
  fmt,
  seed: 42,
  ...readJson(ex.bitbench_fp8_dot256(id, 42)),
}));

const payload = {
  scalars,
  q4k: {
    rawHex: Array.from(rawQ4k, (b) => b.toString(16).padStart(2, "0")).join(""),
    sample: {
      w0: q4k.weights[0],
      w32: q4k.weights[32],
      w128: q4k.weights[128],
      w160: q4k.weights[160],
      w223: q4k.weights[223],
      w255: q4k.weights[255],
    },
  },
  dot256,
};

fs.writeFileSync(outPath, JSON.stringify(payload, null, 2) + "\n");
console.log(`capture_wasm_oracle: wrote ${scalars.length} scalar vectors + Q4_K + ${dot256.length} FP8 dot256 reports to ${outPath}`);
