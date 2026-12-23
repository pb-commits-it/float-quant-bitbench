export interface WasmMeta {
  wasmRawBytes: number;
  wasmRawGzipBytes: number;
  wasmRawBrotliBytes: number;
  embeddedJsBytes: number;
  embeddedJsGzipBytes: number;
  embeddedJsBrotliBytes: number;
}

export interface PositLayout {
  regime_bits: number;
  exp_bits: number;
  frac_bits: number;
  regime_k: number;
}

export interface DecodedScalarJson {
  bit_width: number;
  raw_bits_hex: string;
  bits_lo: number;
  bits_hi: number;
  category: "Zero" | "Subnormal" | "Normal" | "Infinity" | "NaN" | "NaR";
  neg?: boolean;
  quiet?: boolean;
  payload?: number;
  exact_decimal: string;
  exact_len: number;
  prev_ulp_bits: string | null;
  next_ulp_bits: string | null;
  ulp_distance_f64: number | null;
  posit_layout?: PositLayout;
}

export interface MxFp4BlockJson {
  scale_e8m0: number;
  is_nan_scale: boolean;
  scale_exp2: number | null;
  values: Array<number | null>;
}

export interface Q4KBlockJson {
  d_hex: string;
  d_exact: string;
  dmin_hex: string;
  dmin_exact: string;
  subblocks: Array<{ sc: number; m: number }>;
  weights: Array<number | null>;
}

export interface Q4KOutlierJson {
  raw_hex: string;
  d_f32: number;
  dmin_f32: number;
  rmse: number;
  max_abs_err: number;
  subblock_rmse: number[];
  subblock_max_err: number[];
  subblocks: Array<{ sc: number; m: number }>;
}

export interface SwampStepJson {
  term: number | null;
  naive: number | null;
  kahan: number | null;
  neumaier: number | null;
  exact: number | null;
  naive_abs_err: number | null;
  neumaier_abs_err: number | null;
}

export interface SwampingJson {
  exact_ok: boolean;
  steps: SwampStepJson[];
}

export interface Fp8Dot256Json {
  exact_ok: boolean;
  fp8_acc: number | null;
  fp16_acc: number | null;
  fp32_acc: number | null;
  fp32_neumaier: number | null;
  exact: number | null;
  fp8_abs_err: number | null;
  fp16_abs_err: number | null;
  fp32_abs_err: number | null;
  fp32_neumaier_abs_err: number | null;
  fp8_stall_value: number | null;
  fp8_stall_after_terms: number;
  fp8_stall_ulp: number | null;
  fp8_stall_min_step: number | null;
  fp8_swamped_terms: number;
  fp8_max_swamped_prod: number | null;
  fp8_cancel_term: number | null;
  checkpoints_fp8_err: Array<number | null>;
  checkpoints_fp16_err: Array<number | null>;
  checkpoints_fp32_err: Array<number | null>;
}

interface RawExports {
  memory: WebAssembly.Memory;
  bitbench_abi_version(): number;
  bitbench_in_buf_ptr(): number;
  bitbench_in_buf_cap(): number;
  bitbench_out_buf_ptr(): number;
  bitbench_out_buf_cap(): number;
  bitbench_decode_scalar(fmtId: number, lo: number, hi: number): number;
  bitbench_encode_scalar(fmtId: number, val: number, rmId: number, flags: number): number;
  bitbench_mxfp4_block_inspect(len: number): number;
  bitbench_q4k_inspect(len: number): number;
  bitbench_q4k_outlier_demo(outlierMag: number, outlierIdx: number): number;
  bitbench_swamping_classic(fmtId: number, big: number, small: number, count: number): number;
  bitbench_fp8_dot256(fmtId: number, seed: number): number;
}

declare global {
  interface Window {
    __BITBENCH_WASM_B64__?: string;
    __BITBENCH_WASM_META__?: WasmMeta;
  }
}

export class BitbenchWasm {
  private readonly ex: RawExports;
  private readonly decoder = new TextDecoder("utf-8");
  public readonly meta: WasmMeta | null;

  private constructor(ex: RawExports, meta: WasmMeta | null) {
    this.ex = ex;
    this.meta = meta;
  }

  public static async loadFromEmbedded(): Promise<BitbenchWasm> {
    const b64 = window.__BITBENCH_WASM_B64__;
    if (!b64) throw new Error("Embedded WASM payload missing");
    const bin = atob(b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    const { instance } = await WebAssembly.instantiate(bytes, {});
    const ex = instance.exports as unknown as RawExports;
    if (ex.bitbench_abi_version() !== 1) {
      throw new Error(`Unsupported WASM ABI version: ${ex.bitbench_abi_version()}`);
    }
    return new BitbenchWasm(ex, window.__BITBENCH_WASM_META__ ?? null);
  }

  private readJson<T>(rc: number): T {
    if (rc <= 0) throw new Error(`WASM call failed with code ${rc}`);
    const ptr = this.ex.bitbench_out_buf_ptr();
    const cap = this.ex.bitbench_out_buf_cap();
    if (rc > cap) throw new Error(`WASM output ${rc} exceeds capacity ${cap}`);
    const slice = new Uint8Array(this.ex.memory.buffer, ptr, rc);
    return JSON.parse(this.decoder.decode(slice)) as T;
  }

  private writeInBuf(data: Uint8Array): void {
    const cap = this.ex.bitbench_in_buf_cap();
    if (data.length > cap) throw new Error(`Input ${data.length} exceeds cap ${cap}`);
    new Uint8Array(this.ex.memory.buffer, this.ex.bitbench_in_buf_ptr(), data.length).set(data);
  }

  public decodeScalar(fmtId: number, bits: bigint): DecodedScalarJson {
    const lo = Number(bits & 0xffff_ffffn) >>> 0;
    const hi = Number((bits >> 32n) & 0xffff_ffffn) >>> 0;
    return this.readJson<DecodedScalarJson>(this.ex.bitbench_decode_scalar(fmtId, lo, hi));
  }

  public encodeScalar(fmtId: number, val: number, rmId: number, ftz: boolean, sat: boolean): DecodedScalarJson {
    const flags = (ftz ? 1 : 0) | (sat ? 2 : 0);
    return this.readJson<DecodedScalarJson>(this.ex.bitbench_encode_scalar(fmtId, val, rmId, flags));
  }

  public inspectMxFp4Block(bytes17: Uint8Array): MxFp4BlockJson {
    this.writeInBuf(bytes17);
    return this.readJson<MxFp4BlockJson>(this.ex.bitbench_mxfp4_block_inspect(bytes17.length));
  }

  public inspectQ4K(bytes144: Uint8Array): Q4KBlockJson {
    this.writeInBuf(bytes144);
    return this.readJson<Q4KBlockJson>(this.ex.bitbench_q4k_inspect(bytes144.length));
  }

  public q4kOutlierDemo(outlierMag: number, outlierIdx: number): Q4KOutlierJson {
    return this.readJson<Q4KOutlierJson>(this.ex.bitbench_q4k_outlier_demo(outlierMag, outlierIdx));
  }

  public swampingClassic(fmtId: number, big: number, small: number, count: number): SwampingJson {
    return this.readJson<SwampingJson>(this.ex.bitbench_swamping_classic(fmtId, big, small, count));
  }

  public fp8Dot256(fmtId: number, seed: number): Fp8Dot256Json {
    return this.readJson<Fp8Dot256Json>(this.ex.bitbench_fp8_dot256(fmtId, seed));
  }
}
