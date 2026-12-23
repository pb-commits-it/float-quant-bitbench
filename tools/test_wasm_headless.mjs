import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";

const wasmPath = process.argv[2] || path.resolve("dist/bitbench.wasm");
assert.ok(fs.existsSync(wasmPath), `WASM artifact missing: ${wasmPath}`);

const bytes = fs.readFileSync(wasmPath);
assert.ok(bytes.length > 0 && bytes.length < 90 * 1024, `WASM size ${bytes.length} B exceeds 90 KiB budget`);

const mod = await WebAssembly.compile(bytes);
const imports = WebAssembly.Module.imports(mod);
assert.equal(imports.length, 0, `Expected 0 WASM imports, got ${JSON.stringify(imports)}`);

const inst = await WebAssembly.instantiate(mod, {});
const ex = inst.exports;
assert.equal(ex.bitbench_abi_version(), 1);

// Verify exact 4 MiB (64-page) linear memory cap DoS guard
const curPages = ex.memory.buffer.byteLength / 65536;
assert.ok(curPages > 0 && curPages <= 64, `unexpected initial pages=${curPages}`);
const prevPages = ex.memory.grow(64 - curPages);
assert.equal(prevPages, curPages, "grow up to exact 64-page (4 MiB) cap must succeed");
assert.equal(ex.memory.buffer.byteLength, 64 * 65536);
assert.throws(() => ex.memory.grow(1), RangeError, "memory.grow past 64 pages (4 MiB) must throw RangeError");

const dec = new TextDecoder("utf-8");
function readJson(rc) {
  assert.ok(rc > 0, `Expected positive JSON length, got rc=${rc}`);
  const ptr = ex.bitbench_out_buf_ptr();
  const cap = ex.bitbench_out_buf_cap();
  assert.ok(rc <= cap, `rc=${rc} > cap=${cap}`);
  const slice = new Uint8Array(ex.memory.buffer, ptr, rc);
  return JSON.parse(dec.decode(slice));
}

// 1. FP64 2^-1074 exact 1,076-char decimal
const sub64 = readJson(ex.bitbench_decode_scalar(0, 1, 0));
assert.equal(sub64.category, "Subnormal");
assert.equal(sub64.exact_decimal.length, 1076);
assert.ok(sub64.exact_decimal.startsWith("0.000000000000"));
assert.ok(sub64.exact_decimal.endsWith("265625"));

// 2. 0.1 + 0.2 exact FP64 decimal
const sumBits = new BigUint64Array(new Float64Array([0.1 + 0.2]).buffer)[0];
const sumRes = readJson(
  ex.bitbench_decode_scalar(0, Number(sumBits & 0xffff_ffffn), Number(sumBits >> 32n))
);
assert.equal(sumRes.exact_decimal, "0.3000000000000000444089209850062616169452667236328125");

// 3. OCP E4M3 0x7E (448) vs 0x7F (NaN)
const e4Max = readJson(ex.bitbench_decode_scalar(4, 0x7e, 0));
assert.equal(e4Max.exact_decimal, "448");
assert.equal(e4Max.next_ulp_bits, null);
const e4Nan = readJson(ex.bitbench_decode_scalar(4, 0x7f, 0));
assert.equal(e4Nan.category, "NaN");

// 4. OCP MXFP4 E8M0 = 0xFF => NaN (both scalar and 17-byte block)
const mxNan = readJson(ex.bitbench_decode_scalar(6, 0xff2, 0));
assert.equal(mxNan.category, "NaN");
const inPtr = ex.bitbench_in_buf_ptr();
const inView = new Uint8Array(ex.memory.buffer, inPtr, ex.bitbench_in_buf_cap());
inView[0] = 0xff;
inView.fill(0x21, 1, 17);
const mxBlk = readJson(ex.bitbench_mxfp4_block_inspect(17));
assert.equal(mxBlk.is_nan_scale, true);
assert.equal(mxBlk.values.length, 32);
assert.ok(mxBlk.values.every((v) => v === null));

// 5. Golden 144-byte GGUF Q4_K block (w = d*sc*q - dmin*m)
const rawQ4k = new Uint8Array(144);
rawQ4k[0] = 0x00; rawQ4k[1] = 0x38; // d = 0.5
rawQ4k[2] = 0x00; rawQ4k[3] = 0x34; // dmin = 0.25
rawQ4k.set([0x41, 0x85, 0xd1, 0xff, 0x40, 0x83, 0xd5, 0xed, 0xd3, 0x95, 0x72, 0xde], 4);
rawQ4k[16] = 0xb4;
rawQ4k[16 + 64] = 0x97;
rawQ4k[16 + 127] = 0xf0;
inView.set(rawQ4k, 0);
const q4k = readJson(ex.bitbench_q4k_inspect(144));
assert.equal(q4k.weights[0], 2.0);
assert.equal(q4k.weights[32], 26.75);
assert.equal(q4k.weights[128], 59.25);
assert.equal(q4k.weights[160], 156.25);
assert.equal(q4k.weights[223], -13.75);
assert.equal(q4k.weights[255], 449.75);

// 6. Q4_K outlier demo & Swamping 1e8 + 1.0 - 1e8 & FP8 256-way dot product
const demo = readJson(ex.bitbench_q4k_outlier_demo(24.0, 0));
assert.equal(demo.subblock_rmse.length, 8);
assert.ok(demo.rmse > 0.1);

const sw = readJson(ex.bitbench_swamping_classic(1, 1e8, 1.0, 1));
const swLast = sw.steps[sw.steps.length - 1];
assert.equal(swLast.naive, 0.0);
assert.equal(swLast.neumaier, 1.0);
assert.equal(swLast.exact, 1.0);

const dot = readJson(ex.bitbench_fp8_dot256(4, 42));
assert.equal(dot.exact_ok, true);
assert.equal(dot.fp8_acc, 0.0);
assert.equal(dot.fp8_stall_value, 256.0);
assert.equal(dot.fp8_stall_after_terms, 1);
assert.equal(dot.fp8_stall_ulp, 32.0);
assert.equal(dot.fp8_stall_min_step, 8.0);
assert.equal(dot.fp8_swamped_terms, 254);
assert.equal(dot.fp8_cancel_term, -256.0);
assert.ok(dot.fp8_abs_err > dot.fp32_abs_err);

const dot5 = readJson(ex.bitbench_fp8_dot256(5, 42));
assert.equal(dot5.exact_ok, true);
assert.equal(dot5.fp8_acc, 0.0);
assert.equal(dot5.fp8_stall_value, 256.0);
assert.equal(dot5.fp8_stall_ulp, 64.0);
assert.equal(dot5.fp8_stall_min_step, 16.0);
assert.equal(dot5.fp8_swamped_terms, 254);

// 7. Adversarial / out-of-bounds calls return negative error codes without trapping
assert.ok(ex.bitbench_decode_scalar(99, 0, 0) < 0);
assert.ok(ex.bitbench_encode_scalar(0, 1.0, 99, 0) < 0);
assert.ok(ex.bitbench_q4k_inspect(143) < 0);
assert.ok(ex.bitbench_q4k_inspect(999999) < 0);
assert.ok(ex.bitbench_mxfp4_block_inspect(16) < 0);
assert.ok(ex.bitbench_swamping_classic(1, 1e8, 1.0, 1000000) < 0);
assert.ok(ex.bitbench_fp8_dot256(0, 42) < 0);

console.log(`test_wasm_headless: PASS (${bytes.length} B uncompressed, 0 imports, all assertions OK)`);
