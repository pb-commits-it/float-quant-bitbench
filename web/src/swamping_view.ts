import { BitbenchWasm, Fp8Dot256Json } from "./wasm";

const SVG_NS = "http://www.w3.org/2000/svg";

function svgEl(tag: string, attrs: Record<string, string | number>): SVGElement {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  return el;
}

export function fmtNum(v: number | null | undefined, digits = 4): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return "NaN";
  if (Math.abs(v) >= 1e5 || (v !== 0 && Math.abs(v) < 1e-3)) return v.toExponential(3);
  return Number(v.toFixed(digits)).toString();
}

export class SwampingController {
  private readonly wasm: BitbenchWasm;
  private swampCount = 1;
  private dotFmtId = 4;

  constructor(wasm: BitbenchWasm) {
    this.wasm = wasm;
    document.querySelectorAll<HTMLButtonElement>(".swamp-cnt-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        this.swampCount = Number(btn.dataset.count || "1");
        this.renderSwamping();
      });
    });
    document.querySelectorAll<HTMLButtonElement>(".dot-fmt-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        this.dotFmtId = Number(btn.dataset.fmtId || "4");
        this.renderDot256();
      });
    });
    this.renderSwamping();
    this.renderDot256();
  }

  public renderSwamping(): void {
    document.querySelectorAll<HTMLButtonElement>(".swamp-cnt-btn").forEach((b) => {
      b.setAttribute("aria-pressed", String(Number(b.dataset.count) === this.swampCount));
    });
    const trace = this.wasm.swampingClassic(1, 1e8, 1.0, this.swampCount);
    const tbody = document.getElementById("swamp-tbody");
    const pill = document.getElementById("swamp-pill");
    const last = trace.steps[trace.steps.length - 1];
    if (pill && last) {
      const lost = (last.naive_abs_err ?? 0) > 0;
      pill.textContent = lost
        ? `Naive FP32 lost ${fmtNum(last.naive_abs_err, 2)} (exact=${fmtNum(last.exact, 2)})`
        : "Zero drift";
      pill.className = "status-pill " + (lost ? "alert" : "ok");
    }
    if (!tbody) return;
    tbody.replaceChildren();
    const indices =
      trace.steps.length <= 6
        ? trace.steps.map((_, i) => i)
        : [0, 1, 2, Math.floor(trace.steps.length / 2), trace.steps.length - 2, trace.steps.length - 1];
    for (const i of indices) {
      const st = trace.steps[i];
      const tr = document.createElement("tr");
      const cells = [
        String(i + 1),
        fmtNum(st.term, 2),
        fmtNum(st.naive, 2),
        fmtNum(st.kahan, 2),
        fmtNum(st.neumaier, 2),
        fmtNum(st.exact, 2),
      ];
      cells.forEach((txt, ci) => {
        const td = document.createElement("td");
        td.textContent = txt;
        if (ci === 2 && (st.naive_abs_err ?? 0) > 0) td.className = "err-text";
        if ((ci === 4 || ci === 5) && (st.neumaier_abs_err ?? 0) === 0) td.className = "ok-text";
        tr.appendChild(td);
      });
      tbody.appendChild(tr);
    }
  }

  public renderDot256(): void {
    document.querySelectorAll<HTMLButtonElement>(".dot-fmt-btn").forEach((b) => {
      b.setAttribute("aria-pressed", String(Number(b.dataset.fmtId) === this.dotFmtId));
    });
    const dot: Fp8Dot256Json = this.wasm.fp8Dot256(this.dotFmtId, 42);
    const fmtSlug = this.dotFmtId === 5 ? "e5m2" : "e4m3";
    const meta = document.getElementById("dot-summary");
    const diag = document.getElementById("dot-diagnosis");
    const summaryText = `Exact=${fmtNum(dot.exact, 4)} · FP8 acc=${fmtNum(dot.fp8_acc, 4)} (|err|=${fmtNum(dot.fp8_abs_err, 3)}) · FP16 |err|=${fmtNum(dot.fp16_abs_err, 4)} · FP32 |err|=${fmtNum(dot.fp32_abs_err, 5)}`;
    let diagnosisText = "";
    if (dot.fp8_acc === null || !Number.isFinite(dot.fp8_acc)) {
      diagnosisText = `FP8 accumulator became non-finite (${fmtSlug.toUpperCase()} overflow/NaN).`;
    } else if (dot.fp8_swamped_terms > 0) {
      const termWord = dot.fp8_stall_after_terms === 1 ? "term" : "terms";
      const cancelSuffix =
        dot.fp8_cancel_term !== null && dot.fp8_cancel_term !== 0
          ? dot.fp8_acc === 0
            ? `, then final ${fmtNum(dot.fp8_cancel_term, 2)} cancels to 0`
            : `, then ${fmtNum(dot.fp8_cancel_term, 2)} leaves ${fmtNum(dot.fp8_acc, 4)}`
          : "";
      diagnosisText =
        `FP8 accumulator stalls at ${fmtNum(dot.fp8_stall_value, 2)} after ${dot.fp8_stall_after_terms} ${termWord} ` +
        `because ULP(${fmtNum(dot.fp8_stall_value, 2)})=${fmtNum(dot.fp8_stall_ulp, 2)} swamps ` +
        `${dot.fp8_swamped_terms} terms (max |prod|=${fmtNum(dot.fp8_max_swamped_prod, 2)} < ${fmtNum(dot.fp8_stall_min_step, 2)})${cancelSuffix}.`;
    } else {
      diagnosisText = `FP8 accumulator finishes at ${fmtNum(dot.fp8_acc, 4)} without stalling.`;
    }
    if (diag) {
      diag.textContent = diagnosisText;
    }
    if (meta) {
      meta.textContent = summaryText;
      meta.dataset.dotJson = JSON.stringify({
        fmt: fmtSlug,
        seed: 42,
        ...dot,
        summaryText,
        diagnosisText,
      });
    }
    const svg = document.getElementById("dot-svg") as unknown as SVGSVGElement | null;
    if (!svg) return;
    svg.replaceChildren();
    const s8 = dot.checkpoints_fp8_err.map((v) => v ?? 0);
    const s16 = dot.checkpoints_fp16_err.map((v) => v ?? 0);
    const s32 = dot.checkpoints_fp32_err.map((v) => v ?? 0);
    const maxY = Math.max(1e-4, ...s8, ...s16, ...s32);
    const pts = (arr: number[]) =>
      arr.map((v, i) => `${(24 + (i * 500) / 15).toFixed(1)},${(116 - (v / maxY) * 90).toFixed(1)}`).join(" ");

    svg.appendChild(svgEl("line", { x1: 24, y1: 116, x2: 524, y2: 116, stroke: "currentColor", "stroke-opacity": "0.35" }));
    svg.appendChild(svgEl("polyline", { points: pts(s8), fill: "none", stroke: "var(--verm)", "stroke-width": "2" }));
    svg.appendChild(svgEl("polyline", { points: pts(s16), fill: "none", stroke: "var(--cy-ink)", "stroke-width": "1.6", "stroke-dasharray": "4 2" }));
    svg.appendChild(svgEl("polyline", { points: pts(s32), fill: "none", stroke: "currentColor", "stroke-width": "1.4" }));

    const leg = svgEl("text", { x: 24, y: 14, "font-family": "IBM Plex Mono, monospace", "font-size": "10", fill: "currentColor" });
    leg.textContent = `256-way dot |err| vs Exact i128 (max ${fmtNum(maxY, 2)}): solid=FP8, dashed=FP16, ink=FP32`;
    svg.appendChild(leg);
  }
}
