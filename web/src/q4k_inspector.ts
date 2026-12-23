import { fmtNum, SwampingController } from "./swamping_view";
import { BitbenchWasm, Q4KBlockJson, Q4KOutlierJson } from "./wasm";

const SVG_NS = "http://www.w3.org/2000/svg";

export function makeGoldenQ4KBytes(): Uint8Array {
  const raw = new Uint8Array(144);
  raw[0] = 0x00; raw[1] = 0x38; // d = 0.5 (FP16 LE)
  raw[2] = 0x00; raw[3] = 0x34; // dmin = 0.25 (FP16 LE)
  raw.set([0x41, 0x85, 0xd1, 0xff, 0x40, 0x83, 0xd5, 0xed, 0xd3, 0x95, 0x72, 0xde], 4);
  raw[16] = 0xb4;       // w[0]=2.0, w[32]=26.75
  raw[16 + 64] = 0x97;  // w[128]=59.25, w[160]=156.25
  raw[16 + 127] = 0xf0; // w[223]=-13.75, w[255]=449.75
  return raw;
}

function hexToBytes144(hex: string): Uint8Array {
  const out = new Uint8Array(144);
  for (let i = 0; i < 144 && i * 2 + 1 < hex.length; i++) {
    out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

function svgEl(tag: string, attrs: Record<string, string | number>): SVGElement {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  return el;
}

export class BlockQuantController {
  private readonly wasm: BitbenchWasm;
  private q4kBytes: Uint8Array = new Uint8Array(144);
  private q4kOutlier: Q4KOutlierJson | null = null;
  private q4kInspect: Q4KBlockJson | null = null;
  private selectedSeg = "sb0";
  private mxScale = 0x7f;
  private readonly mxNibbles = new Uint8Array(16).fill(0x32);
  public readonly swamping: SwampingController;

  constructor(wasm: BitbenchWasm) {
    this.wasm = wasm;
    this.swamping = new SwampingController(wasm);
    this.bindEvents();
    this.runOutlierDemo(24.0, 0);
    this.renderMxFp4();
  }

  private bindEvents(): void {
    const slider = document.getElementById("q4k-outlier-slider") as HTMLInputElement | null;
    const idxSel = document.getElementById("q4k-outlier-idx") as HTMLSelectElement | null;
    const byteIdxIn = document.getElementById("q4k-byte-idx") as HTMLSelectElement | null;
    if (byteIdxIn && byteIdxIn.options.length === 0) {
      for (let i = 0; i < 144; i++) {
        const opt = document.createElement("option");
        opt.value = String(i);
        const tag = i < 2 ? "d" : i < 4 ? "dmin" : i < 16 ? `sc[${i - 4}]` : `qs[${i - 16}]`;
        opt.textContent = `B${i} (${tag})`;
        byteIdxIn.appendChild(opt);
      }
    }
    const triggerOutlier = () => {
      this.runOutlierDemo(slider ? Number(slider.value) : 24.0, idxSel ? Number(idxSel.value) : 0);
    };
    slider?.addEventListener("input", triggerOutlier);
    idxSel?.addEventListener("change", triggerOutlier);
    document.getElementById("q4k-load-outlier")?.addEventListener("click", () => {
      if (slider) slider.value = "24";
      if (idxSel) idxSel.value = "0";
      this.runOutlierDemo(24.0, 0);
    });
    document.getElementById("q4k-load-golden")?.addEventListener("click", () => this.loadGoldenQ4K());
    document.getElementById("q4k-byte-xor")?.addEventListener("click", () => {
      const i = byteIdxIn ? Number(byteIdxIn.value) : 16;
      if (i >= 0 && i < 144) {
        this.q4kBytes[i] ^= 0x01;
        this.q4kOutlier = null;
        this.q4kInspect = this.wasm.inspectQ4K(this.q4kBytes);
        this.renderQ4K();
      }
    });
    document.querySelectorAll<HTMLButtonElement>(".q4k-seg-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        this.selectedSeg = btn.dataset.seg || "sb0";
        this.renderQ4K();
      });
    });
    document.getElementById("mx-dec")?.addEventListener("click", () => {
      this.mxScale = (this.mxScale + 255) & 0xff;
      this.renderMxFp4();
    });
    document.getElementById("mx-inc")?.addEventListener("click", () => {
      this.mxScale = (this.mxScale + 1) & 0xff;
      this.renderMxFp4();
    });
    document.getElementById("mx-nan")?.addEventListener("click", () => {
      this.mxScale = 0xff;
      this.renderMxFp4();
    });
    document.getElementById("mx-reset")?.addEventListener("click", () => {
      this.mxScale = 0x7f;
      this.renderMxFp4();
    });
  }

  public runOutlierDemo(mag: number, idx: number): void {
    const valEl = document.getElementById("q4k-outlier-val");
    if (valEl) valEl.textContent = `${mag.toFixed(1)} @ w[${idx}]`;
    this.q4kOutlier = this.wasm.q4kOutlierDemo(mag, idx);
    this.q4kBytes = hexToBytes144(this.q4kOutlier.raw_hex);
    this.q4kInspect = this.wasm.inspectQ4K(this.q4kBytes);
    this.renderQ4K();
  }

  public loadGoldenQ4K(): void {
    this.q4kBytes = makeGoldenQ4KBytes();
    this.q4kOutlier = null;
    this.q4kInspect = this.wasm.inspectQ4K(this.q4kBytes);
    this.renderQ4K();
  }

  private renderQ4K(): void {
    const insp = this.q4kInspect;
    if (!insp) return;
    document.querySelectorAll<HTMLButtonElement>(".q4k-seg-btn").forEach((b) => {
      b.setAttribute("aria-pressed", String(b.dataset.seg === this.selectedSeg));
    });
    const mem = document.getElementById("q4k-mem-strip");
    if (mem) {
      mem.replaceChildren();
      for (let i = 0; i < 144; i++) {
        const c = document.createElement("div");
        let cls = "mem-cell";
        if (i < 2) cls += " d";
        else if (i < 4) cls += " dmin";
        else if (i < 16) cls += " sc";
        else if (this.selectedSeg.startsWith("sb")) {
          const g = Math.floor(Number(this.selectedSeg.slice(2)) / 2);
          if (i >= 16 + g * 32 && i < 16 + (g + 1) * 32) cls += " hot";
        }
        c.className = cls;
        mem.appendChild(c);
      }
    }
    const sumEl = document.getElementById("q4k-summary");
    if (sumEl) {
      const tail = this.q4kOutlier
        ? `RMSE ${this.q4kOutlier.rmse.toFixed(4)} · Max |err| ${this.q4kOutlier.max_abs_err.toFixed(4)}`
        : "Golden ggml-quants.c 144 B vector";
      sumEl.textContent = `d=${insp.d_exact} (${insp.d_hex}) · dmin=${insp.dmin_exact} (${insp.dmin_hex}) · ${tail}`;
    }
    const sampleEl = document.getElementById("q4k-weights-sample");
    if (sampleEl) {
      const w = insp.weights;
      sampleEl.textContent = `w[0]=${fmtNum(w[0])} · w[32]=${fmtNum(w[32])} · w[128]=${fmtNum(w[128])} · w[160]=${fmtNum(w[160])} · w[223]=${fmtNum(w[223])} · w[255]=${fmtNum(w[255])}`;
      sampleEl.dataset.q4kJson = JSON.stringify({
        rawHex: Array.from(this.q4kBytes, (b) => b.toString(16).padStart(2, "0")).join(""),
        dHex: insp.d_hex,
        dminHex: insp.dmin_hex,
        subblocks: insp.subblocks,
        sample: { w0: w[0], w32: w[32], w128: w[128], w160: w[160], w223: w[223], w255: w[255] },
      });
    }
    this.renderQ4KChart();
  }

  private renderQ4KChart(): void {
    const svg = document.getElementById("q4k-rmse-svg") as unknown as SVGSVGElement | null;
    if (!svg || !this.q4kInspect) return;
    svg.replaceChildren();
    const vals = this.q4kOutlier ? this.q4kOutlier.subblock_rmse : this.q4kInspect.subblocks.map((s) => s.sc);
    const maxV = Math.max(1e-6, ...vals);
    const hdr = svgEl("text", { x: 10, y: 14, "font-family": "IBM Plex Mono, monospace", "font-size": "10.5", fill: "currentColor" });
    hdr.textContent = this.q4kOutlier ? "Per-Sub-Block RMSE (SB0..SB7)" : "Unpacked 6-Bit Sub-Block Scales sc[0..7]";
    svg.appendChild(hdr);
    for (let j = 0; j < 8; j++) {
      const h = Math.max(4, Math.round((vals[j] / maxV) * 86));
      const x = 14 + j * 66;
      const y = 114 - h;
      const isHot = vals[j] === maxV && maxV > 0;
      svg.appendChild(svgEl("rect", { x, y, width: 52, height: h, fill: isHot ? "var(--verm)" : "var(--cy-ink)", "fill-opacity": isHot ? "0.85" : "0.65" }));
      const vt = svgEl("text", { x: x + 26, y: y - 4, "font-family": "IBM Plex Mono, monospace", "font-size": "9.5", fill: isHot ? "var(--verm-ink)" : "currentColor", "text-anchor": "middle" });
      vt.textContent = this.q4kOutlier ? vals[j].toFixed(3) : String(vals[j]);
      svg.appendChild(vt);
      const lt = svgEl("text", { x: x + 26, y: 130, "font-family": "IBM Plex Mono, monospace", "font-size": "10", fill: "currentColor", "text-anchor": "middle" });
      lt.textContent = `SB${j}`;
      svg.appendChild(lt);
    }
  }

  private renderMxFp4(): void {
    const raw = new Uint8Array(17);
    raw[0] = this.mxScale;
    raw.set(this.mxNibbles, 1);
    const blk = this.wasm.inspectMxFp4Block(raw);
    const badge = document.getElementById("mx-status");
    if (badge) {
      const hex = "0x" + this.mxScale.toString(16).toUpperCase().padStart(2, "0");
      badge.textContent = blk.is_nan_scale ? `E8M0 = ${hex} -> NaN (all 32 elements poisoned)` : `E8M0 = ${hex} -> scale 2^${blk.scale_exp2}`;
      badge.className = "status-pill " + (blk.is_nan_scale ? "alert" : "ok");
    }
    const grid = document.getElementById("mx-grid");
    if (grid) {
      grid.replaceChildren();
      blk.values.forEach((v, idx) => {
        const cell = document.createElement("div");
        cell.className = "mx-cell" + (v === null ? " nan" : "");
        cell.textContent = `[${idx}] ${v === null ? "NaN" : fmtNum(v, 3)}`;
        grid.appendChild(cell);
      });
    }
  }
}
