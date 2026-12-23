import assert from "node:assert/strict";
import test from "node:test";
import { decodeHash, DEFAULT_STATE, encodeHash, FORMAT_META } from "../dist/url_state.mjs";

test("URL hash round-trips deterministically across all 8 scalar formats and 5 rounding modes", () => {
  const cases = [
    DEFAULT_STATE,
    { fmt: "fp64", bits: 0x0000000000000001n, rm: "rne", ftz: false, sat: false, mode: "scalar", demo: "q4k" },
    { fmt: "fp32", bits: 0x3f800000n, rm: "rtz", ftz: true, sat: false, mode: "scalar", demo: "swamp" },
    { fmt: "fp16", bits: 0x3c00n, rm: "rtn", ftz: false, sat: true, mode: "scalar", demo: "q4k" },
    { fmt: "bf16", bits: 0x3f80n, rm: "rtp", ftz: true, sat: true, mode: "scalar", demo: "mxfp4" },
    { fmt: "e4m3", bits: 0x7en, rm: "rna", ftz: false, sat: true, mode: "scalar", demo: "dot256" },
    { fmt: "e5m2", bits: 0x7bn, rm: "rne", ftz: false, sat: false, mode: "scalar", demo: "dot256" },
    { fmt: "mxfp4", bits: 0xff2n, rm: "rne", ftz: false, sat: false, mode: "block", demo: "mxfp4" },
    { fmt: "posit16", bits: 0x7ffen, rm: "rne", ftz: false, sat: false, mode: "block", demo: "q4k" },
  ];

  for (const state of cases) {
    const hash = encodeHash(state);
    const decoded = decodeHash(hash);
    assert.deepEqual(decoded, state, `Round-trip failed for ${hash}`);
  }
});

test("URL hash handles malformed inputs safely and supports short #f= alias", () => {
  assert.deepEqual(decodeHash(""), DEFAULT_STATE);
  assert.deepEqual(decodeHash("#fmt=bogus&bits=nothex&rm=bad"), DEFAULT_STATE);
  const alias = decodeHash("#f=e4m3&bits=0x1ff&rm=rtz&ftz=1&demo=swamp");
  assert.equal(alias.fmt, "e4m3");
  assert.equal(alias.bits, 0xffn); // masked to 8-bit width
  assert.equal(alias.rm, "rtz");
  assert.equal(alias.ftz, true);
  assert.equal(alias.demo, "swamp");
  assert.equal(Object.keys(FORMAT_META).length, 8);
});

test("URL hash rejects prototype-chain keys without throwing", () => {
  for (const key of ["__proto__", "toString", "constructor", "hasOwnProperty", "valueOf"]) {
    const s1 = decodeHash(`#fmt=${key}&rm=${key}&bits=0x1`);
    assert.equal(s1.fmt, DEFAULT_STATE.fmt, `prototype fmt key ${key} must fall back`);
    assert.equal(s1.rm, DEFAULT_STATE.rm, `prototype rm key ${key} must fall back`);
    const s2 = decodeHash(`#f=${key}&rm=${key}`);
    assert.equal(s2.fmt, DEFAULT_STATE.fmt);
    assert.equal(s2.rm, DEFAULT_STATE.rm);
  }
});
