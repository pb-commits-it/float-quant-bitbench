import { FormatSlug } from "./url_state";
import { DecodedScalarJson } from "./wasm";

interface FormatRange {
  minSubExp: number;
  minNormExp: number;
  maxExp: number;
  minSubLbl: string;
  minNormLbl: string;
  maxLbl: string;
}

const FORMAT_RANGES: Record<FormatSlug, FormatRange> = {
  fp64: { minSubExp: -1074, minNormExp: -1022, maxExp: 1024, minSubLbl: "2^-1074", minNormLbl: "2^-1022", maxLbl: "1.8e308" },
  fp32: { minSubExp: -149, minNormExp: -126, maxExp: 128, minSubLbl: "2^-149", minNormLbl: "2^-126", maxLbl: "3.4e38" },
  fp16: { minSubExp: -24, minNormExp: -14, maxExp: 16, minSubLbl: "2^-24", minNormLbl: "2^-14", maxLbl: "65504" },
  bf16: { minSubExp: -133, minNormExp: -126, maxExp: 128, minSubLbl: "2^-133", minNormLbl: "2^-126", maxLbl: "3.4e38" },
  e4m3: { minSubExp: -9, minNormExp: -6, maxExp: 9, minSubLbl: "2^-9", minNormLbl: "2^-6", maxLbl: "448" },
  e5m2: { minSubExp: -16, minNormExp: -14, maxExp: 16, minSubLbl: "2^-16", minNormLbl: "2^-14", maxLbl: "57344" },
  mxfp4: { minSubExp: -128, minNormExp: -127, maxExp: 130, minSubLbl: "2^-128", minNormLbl: "2^-127", maxLbl: "6*2^127" },
  posit16: { minSubExp: -28, minNormExp: -28, maxExp: 28, minSubLbl: "2^-28", minNormLbl: "useed=4", maxLbl: "2^28" },
};

const SVG_NS = "http://www.w3.org/2000/svg";

function svgEl(tag: string, attrs: Record<string, string | number>): SVGElement {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  return el;
}

function parseExactMagnitude(dec: DecodedScalarJson): { absVal: number; log2Mag: number | null; neg: boolean } {
  const s = dec.exact_decimal;
  if (dec.category === "NaN" || dec.category === "NaR" || dec.category === "Infinity") {
    return { absVal: Number.NaN, log2Mag: null, neg: Boolean(dec.neg) };
  }
  if (dec.category === "Zero") {
    return { absVal: 0, log2Mag: null, neg: Boolean(dec.neg) };
  }
  const neg = s.startsWith("-");
  const body = neg ? s.slice(1) : s;
  const num = Number(body);
  if (num > 0 && Number.isFinite(num)) {
    return { absVal: num, log2Mag: Math.log2(num), neg };
  }
  // Subnormal < 5e-324 fallback via decimal digit count
  const dot = body.indexOf(".");
  if (dot >= 0) {
    const frac = body.slice(dot + 1);
    const firstNz = frac.search(/[1-9]/);
    if (firstNz >= 0) {
      const log10 = -(firstNz + 1);
      return { absVal: Math.pow(10, log10), log2Mag: log10 * Math.LOG2E * Math.LN10, neg };
    }
  }
  return { absVal: 0, log2Mag: null, neg };
}

export function renderNumberLine(
  svg: SVGSVGElement,
  metaEl: HTMLElement,
  fmt: FormatSlug,
  dec: DecodedScalarJson,
  scaleMode: "log" | "linear"
): void {
  svg.replaceChildren();
  const range = FORMAT_RANGES[fmt];
  const X0 = 24;
  const X1 = 936;
  const SPAN = X1 - X0;
  const Y = 40;

  const { absVal, log2Mag, neg } = parseExactMagnitude(dec);

  // Baseline axis
  svg.appendChild(
    svgEl("line", { x1: X0, y1: Y, x2: X1, y2: Y, stroke: "currentColor", "stroke-opacity": "0.35", "stroke-width": "1.5" })
  );

  if (scaleMode === "log") {
    const totalLog = Math.max(1, range.maxExp - range.minSubExp);
    const subRatio = Math.max(0.06, Math.min(0.28, (range.minNormExp - range.minSubExp) / totalLog));
    const subX = X0 + (range.minNormExp === range.minSubExp ? 0 : Math.round(SPAN * subRatio));

    if (subX > X0) {
      svg.appendChild(
        svgEl("rect", { x: X0, y: Y - 12, width: subX - X0, height: 24, fill: "var(--cy-ink)", "fill-opacity": "0.18" })
      );
      svg.appendChild(
        svgEl("line", { x1: subX, y1: Y - 18, x2: subX, y2: Y + 16, stroke: "var(--cy-ink)", "stroke-width": "1.2", "stroke-dasharray": "3 3" })
      );
    }

    // Representable decade ticks
    for (let i = 0; i <= 16; i++) {
      const tx = X0 + (SPAN * i) / 16;
      svg.appendChild(
        svgEl("line", { x1: tx.toFixed(1), y1: Y - 5, x2: tx.toFixed(1), y2: Y + 5, stroke: "currentColor", "stroke-opacity": "0.35", "stroke-width": "1" })
      );
    }

    const addText = (x: number, y: number, txt: string, fill: string, anchor = "start") => {
      const t = svgEl("text", { x: x.toFixed(1), y, "font-family": "IBM Plex Mono, monospace", "font-size": "10.5", fill, "text-anchor": anchor });
      t.textContent = txt;
      svg.appendChild(t);
    };
    addText(X0, 14, `${range.minSubLbl} min`, "currentColor");
    if (subX > X0 + 70) addText(subX + 4, 14, `${range.minNormLbl} normal`, "var(--cy-ink)");
    addText(X1, 14, `${range.maxLbl} max`, "currentColor", "end");

    if (log2Mag !== null) {
      const norm = Math.max(0, Math.min(1, (log2Mag - range.minSubExp) / totalLog));
      const mx = X0 + norm * SPAN;
      svg.appendChild(svgEl("line", { x1: mx.toFixed(1), y1: Y - 18, x2: mx.toFixed(1), y2: Y + 16, stroke: "var(--verm)", "stroke-width": "1.5" }));
      svg.appendChild(svgEl("circle", { cx: mx.toFixed(1), cy: Y, r: "5.5", fill: "var(--verm)" }));
      addText(Math.max(X0 + 40, Math.min(X1 - 40, mx)), 63, `${neg ? "-" : "+"}2^${log2Mag.toFixed(1)}`, "var(--verm-ink)", "middle");
    } else {
      addText((X0 + X1) / 2, 63, `Category: ${dec.category}`, dec.category === "Zero" ? "var(--cy-ink)" : "var(--verm-ink)", "middle");
    }
    metaEl.textContent = `LOG2 MAGNITUDE DENSITY · ${range.minSubLbl} -> ${range.maxLbl}`;
  } else {
    // Linear local ULP window: [x - 4*ULP, x + 4*ULP]
    const ulp = dec.ulp_distance_f64;
    const midX = (X0 + X1) / 2;
    const stepPx = SPAN / 8;
    for (let k = -4; k <= 4; k++) {
      const tx = midX + k * stepPx;
      svg.appendChild(
        svgEl("line", {
          x1: tx.toFixed(1),
          y1: k === 0 ? Y - 16 : Y - 9,
          x2: tx.toFixed(1),
          y2: k === 0 ? Y + 14 : Y + 9,
          stroke: k === 0 ? "var(--verm)" : "var(--cy-ink)",
          "stroke-width": k === 0 ? "2" : "1.2",
        })
      );
      const lbl = svgEl("text", { x: tx.toFixed(1), y: 63, "font-family": "IBM Plex Mono, monospace", "font-size": "10", fill: k === 0 ? "var(--verm-ink)" : "currentColor", "text-anchor": "middle" });
      lbl.textContent = k === 0 ? "x" : `${k > 0 ? "+" : ""}${k} ULP`;
      svg.appendChild(lbl);
    }
    svg.appendChild(svgEl("circle", { cx: midX, cy: Y, r: "5.5", fill: "var(--verm)" }));
    const ulpTxt = ulp !== null && Number.isFinite(ulp) ? ulp.toExponential(3) : "N/A";
    const hdr = svgEl("text", { x: midX, y: 14, "font-family": "IBM Plex Mono, monospace", "font-size": "10.5", fill: "var(--cy-ink)", "text-anchor": "middle" });
    hdr.textContent = `Local ±4 ULP neighborhood (1 ULP = ${ulpTxt} · |x| = ${Number.isFinite(absVal) ? absVal.toPrecision(6) : dec.category})`;
    svg.appendChild(hdr);
    metaEl.textContent = `LINEAR ±4 ULP NEIGHBORHOOD · ΔULP = ${ulpTxt}`;
  }
}
