export type FormatSlug =
  | "fp64"
  | "fp32"
  | "fp16"
  | "bf16"
  | "e4m3"
  | "e5m2"
  | "mxfp4"
  | "posit16";

export type RoundSlug = "rne" | "rtz" | "rtn" | "rtp" | "rna";
export type ModeSlug = "scalar" | "block";
export type DemoSlug = "q4k" | "mxfp4" | "swamp" | "dot256";

export interface AppState {
  fmt: FormatSlug;
  bits: bigint;
  rm: RoundSlug;
  ftz: boolean;
  sat: boolean;
  mode: ModeSlug;
  demo: DemoSlug;
}

export const FORMAT_META: Readonly<
  Record<
    FormatSlug,
    { id: number; label: string; width: number; expBits: number; mantBits: number; bias: number }
  >
> = Object.freeze({
  fp64: { id: 0, label: "FP64", width: 64, expBits: 11, mantBits: 52, bias: 1023 },
  fp32: { id: 1, label: "FP32", width: 32, expBits: 8, mantBits: 23, bias: 127 },
  fp16: { id: 2, label: "FP16", width: 16, expBits: 5, mantBits: 10, bias: 15 },
  bf16: { id: 3, label: "BF16", width: 16, expBits: 8, mantBits: 7, bias: 127 },
  e4m3: { id: 4, label: "E4M3", width: 8, expBits: 4, mantBits: 3, bias: 7 },
  e5m2: { id: 5, label: "E5M2", width: 8, expBits: 5, mantBits: 2, bias: 15 },
  mxfp4: { id: 6, label: "MXFP4", width: 12, expBits: 8, mantBits: 4, bias: 127 },
  posit16: { id: 7, label: "Posit16", width: 16, expBits: 1, mantBits: 0, bias: 0 },
});

export const ROUND_IDS: Readonly<Record<RoundSlug, number>> = Object.freeze({
  rne: 0,
  rtz: 1,
  rtn: 2,
  rtp: 3,
  rna: 4,
});

export const DEFAULT_STATE: AppState = {
  fmt: "fp64",
  bits: 0x3fd3333333333334n, // 0.1 + 0.2 in IEEE 754 FP64
  rm: "rne",
  ftz: false,
  sat: false,
  mode: "scalar",
  demo: "q4k",
};

export function maskBits(fmt: FormatSlug, bits: bigint): bigint {
  const w = BigInt(FORMAT_META[fmt].width);
  const mask = w === 64n ? 0xffff_ffff_ffff_ffffn : (1n << w) - 1n;
  return bits & mask;
}

export function formatHex(fmt: FormatSlug, bits: bigint): string {
  const nibbles = Math.ceil(FORMAT_META[fmt].width / 4);
  return "0x" + maskBits(fmt, bits).toString(16).padStart(nibbles, "0");
}

export function encodeHash(state: AppState): string {
  const parts = [
    `fmt=${state.fmt}`,
    `bits=${formatHex(state.fmt, state.bits)}`,
    `rm=${state.rm}`,
    `ftz=${state.ftz ? "1" : "0"}`,
    `sat=${state.sat ? "1" : "0"}`,
    `mode=${state.mode}`,
    `demo=${state.demo}`,
  ];
  return "#" + parts.join("&");
}

function parseFormat(raw: string | null): FormatSlug {
  if (raw && Object.hasOwn(FORMAT_META, raw)) return raw as FormatSlug;
  return DEFAULT_STATE.fmt;
}

function parseRound(raw: string | null): RoundSlug {
  if (raw && Object.hasOwn(ROUND_IDS, raw)) return raw as RoundSlug;
  return DEFAULT_STATE.rm;
}

function parseMode(raw: string | null): ModeSlug {
  return raw === "block" ? "block" : "scalar";
}

function parseDemo(raw: string | null): DemoSlug {
  if (raw === "q4k" || raw === "mxfp4" || raw === "swamp" || raw === "dot256") {
    return raw;
  }
  return DEFAULT_STATE.demo;
}

function parseBits(fmt: FormatSlug, raw: string | null): bigint {
  if (!raw) return maskBits(fmt, DEFAULT_STATE.bits);
  const clean = raw.trim().toLowerCase().replace(/^0x/, "").replace(/_/g, "");
  if (!/^[0-9a-f]{1,16}$/.test(clean)) {
    return maskBits(fmt, DEFAULT_STATE.bits);
  }
  return maskBits(fmt, BigInt("0x" + clean));
}

export function decodeHash(hash: string): AppState {
  const trimmed = (hash || "").replace(/^#/, "");
  if (!trimmed) return { ...DEFAULT_STATE };
  const params = new URLSearchParams(trimmed);
  const fmt = parseFormat(params.get("fmt") ?? params.get("f"));
  const bits = parseBits(fmt, params.get("bits"));
  const rm = parseRound(params.get("rm"));
  const ftz = params.get("ftz") === "1";
  const sat = params.get("sat") === "1";
  const mode = parseMode(params.get("mode"));
  const demo = parseDemo(params.get("demo"));
  return { fmt, bits, rm, ftz, sat, mode, demo };
}
