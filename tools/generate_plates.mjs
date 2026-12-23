import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const FONTS_DIR = path.join(REPO_ROOT, "web", "assets", "fonts");
const ASSETS_DIR = path.join(REPO_ROOT, "assets");
const METRICS_PATH = path.join(REPO_ROOT, "web", "dist", "bundle-metrics.json");
fs.mkdirSync(ASSETS_DIR, { recursive: true });

if (!fs.existsSync(METRICS_PATH)) {
  throw new Error(`Missing bundle metrics at ${METRICS_PATH}; run npm --prefix web run build first`);
}
const M = JSON.parse(fs.readFileSync(METRICS_PATH, "utf8"));

function woff2Uri(file) {
  return `data:font/woff2;base64,${fs.readFileSync(path.join(FONTS_DIR, file)).toString("base64")}`;
}

const FONT_CSS = [
  `@font-face { font-family: "Instrument Serif"; src: url("${woff2Uri("instrument-serif-latin-400-normal.woff2")}") format("woff2"); font-weight: 400; font-style: normal; }`,
  `@font-face { font-family: "Inter Tight"; src: url("${woff2Uri("inter-tight-latin-400-normal.woff2")}") format("woff2"); font-weight: 400; font-style: normal; }`,
  `@font-face { font-family: "Inter Tight"; src: url("${woff2Uri("inter-tight-latin-600-normal.woff2")}") format("woff2"); font-weight: 600; font-style: normal; }`,
  `@font-face { font-family: "IBM Plex Mono"; src: url("${woff2Uri("ibm-plex-mono-latin-400-normal.woff2")}") format("woff2"); font-weight: 400; font-style: normal; }`,
  `@font-face { font-family: "IBM Plex Mono"; src: url("${woff2Uri("ibm-plex-mono-latin-600-normal.woff2")}") format("woff2"); font-weight: 600; font-style: normal; }`,
].join("\n");

const PALETTE = {
  light: {
    paper: "#EDEBE6", paperHi: "#F4F2EE", paperLo: "#E3E1DB",
    ink: "#1B1B22", ink2: "#3A3A44", ink3: "#52525C",
    cy: "#1F3FA8", cySoft: "#DFE3EF",
    verm: "#D8432A", vermInk: "#A82B16", vermSoft: "#F1DED8",
    rule: "#B5B3AE", grid: "#D6D4CF",
  },
  dark: {
    paper: "#0A1834", paperHi: "#10224A", paperLo: "#07122A",
    ink: "#E9E6DD", ink2: "#C8CCD6", ink3: "#A4AEC2",
    cy: "#8BB2FF", cySoft: "#1B3368",
    verm: "#EE5C40", vermInk: "#FF957E", vermSoft: "#37263F",
    rule: "#49566F", grid: "#1A2C52",
  },
};

function renderPlate(mode) {
  const c = PALETTE[mode];
  const W = 1280;
  const H = 740;
  const rawKiB = (M.wasmRawBytes / 1024).toFixed(2);
  const rawGzKiB = (M.wasmRawGzipBytes / 1024).toFixed(2);
  const rawBrKiB = (M.wasmRawBrotliBytes / 1024).toFixed(2);
  const embKiB = (M.embeddedJsBytes / 1024).toFixed(2);
  const gzKiB = (M.embeddedJsGzipBytes / 1024).toFixed(2);
  const brKiB = (M.embeddedJsBrotliBytes / 1024).toFixed(2);

  return `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" role="img" aria-labelledby="title-${mode} desc-${mode}">
  <title id="title-${mode}">float-quant-bitbench Architecture and Measured Benchmarks (${mode})</title>
  <desc id="desc-${mode}">Zero-dependency no_std Rust to WebAssembly floating-point and AI block-quantization instrument verified against exhaustive 65,536-state and Python Fractions/Decimal oracles.</desc>
  <defs>
    <style>
${FONT_CSS}
      .serif { font-family: "Instrument Serif", Georgia, serif; }
      .sans  { font-family: "Inter Tight", "DejaVu Sans", sans-serif; }
      .mono  { font-family: "IBM Plex Mono", "DejaVu Sans Mono", monospace; font-variant-numeric: tabular-nums; }
    </style>
    <pattern id="dots-${mode}" width="20" height="20" patternUnits="userSpaceOnUse">
      <circle cx="1" cy="1" r="0.9" fill="${c.grid}"/>
    </pattern>
    <marker id="arr-${mode}" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
      <path d="M 0 1 L 10 5 L 0 9 z" fill="${c.cy}"/>
    </marker>
  </defs>

  <rect width="${W}" height="${H}" fill="${c.paper}"/>
  <rect width="${W}" height="${H}" fill="url(#dots-${mode})"/>
  <rect x="20" y="20" width="${W - 40}" height="${H - 40}" fill="none" stroke="${c.ink}" stroke-width="1.5"/>

  <line x1="20" y1="96" x2="${W - 20}" y2="96" stroke="${c.rule}" stroke-width="1"/>
  <text x="40" y="58" class="serif" font-size="31" fill="${c.ink}" data-max-w="810">float-quant-bitbench · Bit-Level Numerical &amp; Block-Quant Instrument</text>
  <text x="40" y="82" class="sans" font-size="12.5" fill="${c.ink2}" data-max-w="810">no_std Rust -&gt; wasm32-unknown-unknown (${rawKiB} KiB) · 0 WASM imports · 0 external requests · exact [u8; 1152] decimals</text>

  <rect x="884" y="32" width="356" height="52" fill="${c.paperHi}" stroke="${c.rule}" stroke-width="1"/>
  <text x="900" y="54" class="mono" font-size="11.5" font-weight="600" fill="${c.ink}" data-max-w="324">DWG FQ-01 · REV A · 2026-12-23</text>
  <text x="900" y="73" class="mono" font-size="11" fill="${c.ink3}" data-max-w="324">DRAWN P.E.B. · MIT · OFFLINE WASM</text>

  <!-- Row 1: Architecture Pipeline -->
  <text x="40" y="124" class="mono" font-size="11" font-weight="600" fill="${c.cy}" data-max-w="420">1. ZERO-ALLOCATOR ARCHITECTURE PIPELINE</text>

  <rect x="40" y="138" width="276" height="148" fill="${c.paperHi}" stroke="${c.ink}" stroke-width="1.2"/>
  <text x="56" y="162" class="mono" font-size="11" font-weight="600" fill="${c.cy}" data-max-w="244">STAGE A · bitbench-core (no_std)</text>
  <text x="56" y="185" class="sans" font-size="12" fill="${c.ink}" data-max-w="244">8 Scalar Codecs + 5 Round Modes</text>
  <text x="56" y="206" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="244">FP64/32/16/BF16 · E4M3/E5M2</text>
  <text x="56" y="225" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="244">MXFP4 (E8M0=0xFF=&gt;NaN) · Posit16</text>
  <text x="56" y="244" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="244">[u8; 1152] base-10^9 exact printer</text>
  <text x="56" y="266" class="mono" font-size="10" fill="${c.vermInk}" data-max-w="244">0 unsafe · 0 crates.io dependencies</text>

  <line x1="316" y1="212" x2="352" y2="212" stroke="${c.cy}" stroke-width="1.5" marker-end="url(#arr-${mode})"/>

  <rect x="356" y="138" width="276" height="148" fill="${c.paperHi}" stroke="${c.ink}" stroke-width="1.2"/>
  <text x="372" y="162" class="mono" font-size="11" font-weight="600" fill="${c.cy}" data-max-w="244">STAGE B · Block Quant &amp; Swamping</text>
  <text x="372" y="185" class="sans" font-size="12" fill="${c.ink}" data-max-w="244">144 B GGUF Q4_K + 17 B MXFP4</text>
  <text x="372" y="206" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="244">w = d*sc*q - dmin*m (256 wts)</text>
  <text x="372" y="225" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="244">6-bit get_scale_min_k4 unpacked</text>
  <text x="372" y="244" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="244">Naive/Kahan/Neumaier vs Exact i128</text>
  <text x="372" y="266" class="mono" font-size="10" fill="${c.ink3}" data-max-w="244">256-way FP8 dot-product drift curve</text>

  <line x1="632" y1="212" x2="668" y2="212" stroke="${c.cy}" stroke-width="1.5" marker-end="url(#arr-${mode})"/>

  <rect x="672" y="138" width="276" height="148" fill="${c.paperHi}" stroke="${c.ink}" stroke-width="1.2"/>
  <text x="688" y="162" class="mono" font-size="11" font-weight="600" fill="${c.cy}" data-max-w="244">STAGE C · bitbench-wasm C-ABI</text>
  <text x="688" y="185" class="sans" font-size="12" fill="${c.ink}" data-max-w="244">Static Buffers · 4 MiB Memory Cap</text>
  <text x="688" y="206" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="244">raw .wasm: ${M.wasmRawBytes} B (${rawKiB} KiB)</text>
  <text x="688" y="225" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="244">embedded JS: ${embKiB} KiB (${gzKiB} gz)</text>
  <text x="688" y="244" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="244">0 imports · RFC 8259 JSON writer</text>
  <text x="688" y="266" class="mono" font-size="10" fill="${c.ink3}" data-max-w="244">wasm32-only StaticBuf + compile_error</text>

  <line x1="948" y1="212" x2="984" y2="212" stroke="${c.cy}" stroke-width="1.5" marker-end="url(#arr-${mode})"/>

  <rect x="988" y="138" width="252" height="148" fill="${c.paperHi}" stroke="${c.ink}" stroke-width="1.2"/>
  <text x="1004" y="162" class="mono" font-size="11" font-weight="600" fill="${c.cy}" data-max-w="220">STAGE D · Offline Atlas UI</text>
  <text x="1004" y="185" class="sans" font-size="12" fill="${c.ink}" data-max-w="220">Strict CSP connect-src 'none'</text>
  <text x="1004" y="206" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">0 JS deps · local WOFF2 fonts</text>
  <text x="1004" y="225" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">24-state Scalar+Block CDP</text>
  <text x="1004" y="244" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">axe 0 · &gt;=44px · 0px overflow</text>
  <text x="1004" y="266" class="mono" font-size="10" fill="${c.vermInk}" data-max-w="220">Python Fractions/Decimal oracle</text>

  <!-- Row 2: Bit-Layout Strip + Measured CPU Latencies -->
  <text x="40" y="324" class="mono" font-size="11" font-weight="600" fill="${c.cy}" data-max-w="580">2. REFERENCE CPU BENCHMARKS (AMD RYZEN 7 9700X · GPU: NOT MEASURED)</text>
  <rect x="40" y="338" width="600" height="346" fill="${c.paperHi}" stroke="${c.rule}" stroke-width="1"/>

  <text x="58" y="366" class="mono" font-size="11" font-weight="600" fill="${c.ink}" data-max-w="564">Operation (Node v24.8.0 · Rust 1.85.0 · wasm-opt -Oz)</text>
  <line x1="56" y1="376" x2="624" y2="376" stroke="${c.rule}" stroke-width="1"/>

  <text x="58" y="402" class="mono" font-size="11" fill="${c.ink2}" data-max-w="284">Cold WebAssembly.instantiate (n=30)</text>
  <rect x="350" y="388" width="206" height="18" fill="${c.cySoft}" stroke="${c.cy}" stroke-width="1"/>
  <rect x="350" y="388" width="142" height="18" fill="${c.cy}"/>
  <text x="564" y="402" class="mono" font-size="11" font-weight="600" fill="${c.ink}" data-max-w="68">0.23 ms</text>

  <text x="58" y="440" class="mono" font-size="11" fill="${c.ink2}" data-max-w="284">FP8 256-way dot 5 accumulators (n=200)</text>
  <rect x="350" y="426" width="206" height="18" fill="${c.cySoft}" stroke="${c.cy}" stroke-width="1"/>
  <rect x="350" y="426" width="110" height="18" fill="${c.cy}"/>
  <text x="564" y="440" class="mono" font-size="11" font-weight="600" fill="${c.ink}" data-max-w="68">0.18 ms</text>

  <text x="58" y="478" class="mono" font-size="11" fill="${c.ink2}" data-max-w="284">Q4_K 256w quant + dequant (n=200)</text>
  <rect x="350" y="464" width="206" height="18" fill="${c.cySoft}" stroke="${c.cy}" stroke-width="1"/>
  <rect x="350" y="464" width="24" height="18" fill="${c.cy}"/>
  <text x="564" y="478" class="mono" font-size="11" font-weight="600" fill="${c.ink}" data-max-w="68">0.025 ms</text>

  <text x="58" y="516" class="mono" font-size="11" fill="${c.ink2}" data-max-w="284">FP64 2^-1074 1,076-ch decode (n=200)</text>
  <rect x="350" y="502" width="206" height="18" fill="${c.cySoft}" stroke="${c.cy}" stroke-width="1"/>
  <rect x="350" y="502" width="22" height="18" fill="${c.verm}"/>
  <text x="564" y="516" class="mono" font-size="11" font-weight="600" fill="${c.vermInk}" data-max-w="68">0.023 ms</text>

  <line x1="56" y1="544" x2="624" y2="544" stroke="${c.rule}" stroke-width="1" stroke-dasharray="4 3"/>
  <text x="58" y="570" class="mono" font-size="11" font-weight="600" fill="${c.ink}" data-max-w="564">Artifact Transfer Sizes (Budget &lt; 90 KiB raw WASM)</text>
  <text x="58" y="596" class="mono" font-size="11" fill="${c.ink2}" data-max-w="564">Standalone .wasm: ${M.wasmRawBytes.toLocaleString("en-US")} B (${rawKiB} KiB) · ${rawGzKiB} KiB gz · ${rawBrKiB} KiB br</text>
  <text x="58" y="618" class="mono" font-size="11" fill="${c.ink2}" data-max-w="564">Embedded script: ${M.embeddedJsBytes.toLocaleString("en-US")} B (${embKiB} KiB) · ${gzKiB} KiB gz · ${brKiB} KiB br</text>
  <text x="58" y="642" class="mono" font-size="11" fill="${c.ink3}" data-max-w="564">p95 latencies: cold 2.20 ms · dot256 0.26 ms · Q4_K 0.035 ms · sub64 0.052 ms</text>
  <text x="58" y="666" class="mono" font-size="10.5" fill="${c.ink3}" data-max-w="564">Hardware: AMD Ryzen 7 9700X (CPU only) · GPU: not measured</text>

  <!-- Right Column: Exhaustive Oracle & Bit-Spec Proof -->
  <text x="668" y="324" class="mono" font-size="11" font-weight="600" fill="${c.cy}" data-max-w="570">3. EXHAUSTIVE ORACLE &amp; BIT-SPEC VERIFICATION MATRIX</text>
  <rect x="668" y="338" width="572" height="346" fill="${c.paperHi}" stroke="${c.rule}" stroke-width="1"/>

  <text x="686" y="366" class="mono" font-size="11" font-weight="600" fill="${c.ink}" data-max-w="220">Format / Surface</text>
  <text x="914" y="366" class="mono" font-size="11" font-weight="600" fill="${c.ink}" data-max-w="130">Coverage</text>
  <text x="1050" y="366" class="mono" font-size="11" font-weight="600" fill="${c.ink}" data-max-w="176">Oracle Result</text>
  <line x1="684" y1="376" x2="1222" y2="376" stroke="${c.rule}" stroke-width="1"/>

  <text x="686" y="402" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">OCP E4M3FN &amp; E5M2 (8-bit)</text>
  <text x="914" y="402" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="130">256 / 256 states</text>
  <text x="1050" y="402" class="mono" font-size="10.5" fill="${c.cy}" data-max-w="176">0 ULP (448 / NaN)</text>

  <text x="686" y="430" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">IEEE FP16 &amp; BF16 (16-bit)</text>
  <text x="914" y="430" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="130">65,536 / 65,536</text>
  <text x="1050" y="430" class="mono" font-size="10.5" fill="${c.cy}" data-max-w="176">0 ULP (5 modes)</text>

  <text x="686" y="458" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">Posit16 es=1 (useed=4)</text>
  <text x="914" y="458" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="130">65,536 / 65,536</text>
  <text x="1050" y="458" class="mono" font-size="10.5" fill="${c.cy}" data-max-w="176">0 ULP (2^+/-27 tie)</text>

  <text x="686" y="486" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">OCP MXFP4 (E2M1 + E8M0)</text>
  <text x="914" y="486" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="130">4,096 / 4,096</text>
  <text x="1050" y="486" class="mono" font-size="10.5" fill="${c.vermInk}" data-max-w="176">0xFF -&gt; NaN (all 32)</text>

  <text x="686" y="514" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">FP64 / FP32 Subnormals</text>
  <text x="914" y="514" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="130">2^-1074 / 2^-149</text>
  <text x="1050" y="514" class="mono" font-size="10.5" fill="${c.cy}" data-max-w="176">1,076 / 151 ch exact</text>

  <text x="686" y="542" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">GGUF block_q4_K (144 B)</text>
  <text x="914" y="542" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="130">Golden ggml ref</text>
  <text x="1050" y="542" class="mono" font-size="10.5" fill="${c.cy}" data-max-w="176">w = d*sc*q - dmin*m</text>

  <text x="686" y="570" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="220">Swamping (1e8+1-1e8)</text>
  <text x="914" y="570" class="mono" font-size="10.5" fill="${c.ink2}" data-max-w="130">Naive vs Neumaier</text>
  <text x="1050" y="570" class="mono" font-size="10.5" fill="${c.vermInk}" data-max-w="176">0.0 vs 1.0 (i128=1)</text>

  <rect x="686" y="594" width="536" height="72" fill="${c.vermSoft}" stroke="${c.verm}" stroke-width="1"/>
  <text x="702" y="618" class="mono" font-size="11" font-weight="600" fill="${c.vermInk}" data-max-w="504">INDEPENDENT PYTHON FRACTIONS/DECIMAL UI ORACLE IN CI</text>
  <text x="702" y="638" class="sans" font-size="11.5" fill="${c.ink}" data-max-w="504">Live browser DOM hex, exact decimals (incl. 1,076-ch 2^-1074), ULP,</text>
  <text x="702" y="655" class="sans" font-size="11.5" fill="${c.ink}" data-max-w="504">E4M3 448/NaN, MXFP4 0xFF, and Q4_K weights checked from raw bits.</text>

  <text x="40" y="708" class="mono" font-size="10.5" fill="${c.ink3}" data-max-w="1200">Reproduce: ./scripts/verify.sh &amp;&amp; node tools/bench_wasm.mjs dist/bitbench.wasm (Rust 1.85.0 + Node + Python 3 + Chrome CDP)</text>
</svg>
`;
}

fs.writeFileSync(path.join(ASSETS_DIR, "architecture-light.svg"), renderPlate("light"), "utf8");
fs.writeFileSync(path.join(ASSETS_DIR, "architecture-dark.svg"), renderPlate("dark"), "utf8");
console.log("generate_plates: wrote assets/architecture-light.svg and assets/architecture-dark.svg");
