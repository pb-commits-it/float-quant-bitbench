import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launchHeadlessChrome, startStaticServer } from "./cdp_helper.mjs";

const args = process.argv.slice(2);
let DIST_DIR = path.resolve("web/dist");
let SHOTS_DIR = null;
let ORACLE_OUT = path.resolve("dist/ui-oracle-capture.json");
let REPORT_OUT = null;
for (let i = 0; i < args.length; i++) {
  if (args[i] === "--shots-dir" && args[i + 1]) SHOTS_DIR = path.resolve(args[++i]);
  else if (args[i] === "--oracle-out" && args[i + 1]) ORACLE_OUT = path.resolve(args[++i]);
  else if (args[i] === "--report-out" && args[i + 1]) REPORT_OUT = path.resolve(args[++i]);
  else if (!args[i].startsWith("--")) DIST_DIR = path.resolve(args[i]);
}

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const AXE_PATH = path.join(REPO_ROOT, "web", "node_modules", "axe-core", "axe.min.js");
const PLATE_LIGHT = path.join(REPO_ROOT, "assets", "architecture-light.svg");
const PLATE_DARK = path.join(REPO_ROOT, "assets", "architecture-dark.svg");
const ORACLE_PY = path.join(REPO_ROOT, "tools", "verify_ui_oracle.py");

assert.ok(fs.existsSync(path.join(DIST_DIR, "index.html")), `Missing web/dist at ${DIST_DIR}`);
assert.ok(fs.existsSync(AXE_PATH), `Missing local axe-core at ${AXE_PATH}`);
for (const plate of [PLATE_LIGHT, PLATE_DARK]) {
  assert.ok(fs.existsSync(plate), `Missing SVG plate: ${plate}`);
  assert.ok(fs.readFileSync(plate, "utf8").includes("data:font/woff2;base64,"), `Missing embedded WOFF2: ${plate}`);
}
const axeSrc = fs.readFileSync(AXE_PATH, "utf8");
if (SHOTS_DIR) fs.mkdirSync(SHOTS_DIR, { recursive: true });
fs.mkdirSync(path.dirname(ORACLE_OUT), { recursive: true });

const { server, baseUrl } = await startStaticServer(DIST_DIR, {
  "/plate-light.svg": PLATE_LIGHT,
  "/plate-dark.svg": PLATE_DARK,
});
const { page, evalJson, close } = await launchHeadlessChrome();

await page.send("Page.enable");
await page.send("Runtime.enable");
await page.send("Network.enable");
await page.send("Log.enable");
await page.send("Page.addScriptToEvaluateOnNewDocument", {
  source: `window.__cspViolations = []; document.addEventListener("securitypolicyviolation", (e) => { window.__cspViolations.push({ directive: e.violatedDirective, uri: e.blockedURI }); });`,
});

let consoleErrors = [];
let logErrors = [];
let extReqs = [];
let fetchReqs = [];
page.on("Runtime.consoleAPICalled", (p) => { if (p.type === "error") consoleErrors.push(p); });
page.on("Runtime.exceptionThrown", (p) => consoleErrors.push(p));
page.on("Log.entryAdded", (p) => { if (p.entry?.level === "error") logErrors.push(p.entry); });
page.on("Network.requestWillBeSent", (p) => {
  const u = p.request.url;
  if (!u.startsWith(baseUrl) && !u.startsWith("data:") && u !== "about:blank") extReqs.push(u);
  if (p.type === "Fetch" || p.type === "XHR") fetchReqs.push(u);
});

const VIEWPORTS = [[1024, 768], [1170, 800], [1280, 720], [1440, 900], [1920, 1080], [390, 844]];

async function waitReady() {
  await evalJson(`new Promise((resolve, reject) => {
    const end = Date.now() + 10000;
    const poll = () => {
      if (document.body?.dataset?.wasmReady === "1") return resolve(true);
      if (Date.now() > end) return reject(new Error("WASM ready timeout"));
      setTimeout(poll, 20);
    };
    poll();
  })`);
  await evalJson("document.fonts.ready");
  await new Promise((r) => setTimeout(r, 70));
}

async function scrapeScalar(fmt) {
  return evalJson(`(() => ({
    fmt: ${JSON.stringify(fmt)},
    raw_hex: document.getElementById("ro-hex").textContent.trim(),
    category: document.getElementById("ro-cat").textContent.replace(/^Category:\\s*/, "").split("·")[0].trim(),
    exact_decimal: document.getElementById("ro-dec").dataset.exactFull || "",
    prev_bits: document.getElementById("ro-neighbors").dataset.prevBits || "",
    next_bits: document.getElementById("ro-neighbors").dataset.nextBits || "",
    ulp_raw: document.getElementById("ro-ulp").dataset.ulpRaw || "",
  }))()`);
}

try {
  const report = [];
  // Audit ALL 24 states: 6 viewports x 2 themes x 2 modes (scalar + block)
  for (const mode of ["scalar", "block"]) {
    for (const [w, h] of VIEWPORTS) {
      for (const theme of ["light", "dark"]) {
        consoleErrors = [];
        logErrors = [];
        extReqs = [];
        fetchReqs = [];
        await page.send("Emulation.setDeviceMetricsOverride", {
          width: w, height: h, deviceScaleFactor: 2, mobile: w <= 480,
        });
        await page.send("Page.navigate", { url: `${baseUrl}/?theme=${theme}&still=1#mode=${mode}&demo=q4k` });
        await waitReady();

        const metrics = await evalJson(`(() => {
          const controls = Array.from(document.querySelectorAll("button, a[href], select, input, [role='tab']"))
            .filter((el) => {
              if (el.classList.contains("skip")) return false;
              const r = el.getBoundingClientRect();
              const cs = getComputedStyle(el);
              return r.width > 0 && r.height > 0 && cs.visibility !== "hidden" && cs.display !== "none";
            });
          const undersized = controls
            .map((el) => {
              const r = el.getBoundingClientRect();
              return { tag: el.tagName, id: el.id || el.className, w: Math.round(r.width), h: Math.round(r.height) };
            })
            .filter((c) => c.h < 44 || c.w < 44);
          const shellRect = document.getElementById("instrument-shell").getBoundingClientRect();
          const roRect = document.querySelector(".readout-grid").getBoundingClientRect();
          return {
            overflowPx: Math.max(0, document.documentElement.scrollWidth - window.innerWidth),
            shellTop: Math.round(shellRect.top),
            readoutBottom: Math.round(roRect.bottom),
            fontsLoaded: Array.from(document.fonts).filter((f) => f.status === "loaded").length,
            cspViolations: (window.__cspViolations || []).length,
            undersized,
          };
        })()`);

        await evalJson(`(() => { ${axeSrc}; return true; })()`);
        const axe = await evalJson(`axe.run(document, { rules: { "color-contrast": { enabled: true } } }).then(r => ({
          violations: r.violations.map(v => ({ id: v.id, impact: v.impact, nodes: v.nodes.slice(0, 3).map(n => n.html) }))
        }))`);

        const tag = `${mode} ${w}x${h} ${theme}`;
        assert.equal(metrics.overflowPx, 0, `${tag}: overflow=${metrics.overflowPx}px`);
        assert.equal(consoleErrors.length, 0, `${tag}: console errors ${JSON.stringify(consoleErrors)}`);
        assert.equal(logErrors.length, 0, `${tag}: browser log errors ${JSON.stringify(logErrors)}`);
        assert.equal(metrics.cspViolations, 0, `${tag}: CSP violations detected`);
        assert.equal(extReqs.length, 0, `${tag}: external reqs ${JSON.stringify(extReqs)}`);
        assert.equal(fetchReqs.length, 0, `${tag}: fetch/XHR reqs ${JSON.stringify(fetchReqs)}`);
        assert.equal(metrics.undersized.length, 0, `${tag}: undersized controls ${JSON.stringify(metrics.undersized.slice(0, 5))}`);
        assert.equal(axe.violations.length, 0, `${tag}: axe violations ${JSON.stringify(axe.violations)}`);
        if (w === 390) assert.ok(metrics.shellTop <= 420, `${tag}: shellTop=${metrics.shellTop} > 420`);
        if (mode === "scalar" && w === 1440) assert.ok(metrics.readoutBottom <= 900, `${tag}: readoutBottom=${metrics.readoutBottom} > 900`);

        if (SHOTS_DIR && (mode === "scalar" || (w === 1440 || w === 390))) {
          const png = await page.send("Page.captureScreenshot", { format: "png" });
          const prefix = mode === "scalar" ? "app" : "block";
          fs.writeFileSync(path.join(SHOTS_DIR, `${prefix}-${theme}-${w}x${h}.png`), Buffer.from(png.data, "base64"));
        }
        report.push({ mode, viewport: `${w}x${h}`, theme, ...metrics, axe: axe.violations.length, consoleErrors: 0, logErrors: 0, extReqs: 0, fetchReqs: 0 });
      }
    }
  }

  // Live DOM bit-click mutation + prototype-key resilience + independent Python DOM oracle
  await page.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
  await page.send("Page.navigate", { url: `${baseUrl}/?theme=light&still=1#fmt=toString&rm=constructor` });
  await waitReady();
  assert.equal((await scrapeScalar("fp64")).raw_hex, "0x3fd3333333333334", "Prototype hash keys must fall back cleanly to 0.1+0.2");

  const scalars = [];
  scalars.push(await scrapeScalar("fp64"));
  await evalJson(`document.querySelector('[data-bit-index="0"]').click()`);
  const afterBit0 = await scrapeScalar("fp64");
  assert.equal(afterBit0.raw_hex, "0x3fd3333333333335", "Bit-click failed to mutate decoded state");
  scalars.push(afterBit0);

  await evalJson(`document.getElementById("btn-min-sub").click()`);
  const sub64 = await scrapeScalar("fp64");
  assert.equal(sub64.exact_decimal.length, 1076);
  await evalJson(`document.getElementById("toggle-exact").click()`);
  assert.equal(await evalJson(`!document.getElementById("ro-dec-full").hidden && document.getElementById("ro-dec-full").textContent.length === 1076`), true);
  scalars.push(sub64);

  await evalJson(`document.getElementById("preset-e4m3").click()`);
  scalars.push(await scrapeScalar("e4m3"));
  await evalJson(`document.querySelector('[data-bit-index="0"]').click()`);
  const e4Nan = await scrapeScalar("e4m3");
  assert.equal(e4Nan.category, "NaN");
  scalars.push(e4Nan);

  for (const [fmt, bits] of [["mxfp4", "0xff2"], ["fp32", "0x00000001"], ["posit16", "0x0001"]]) {
    await evalJson(`window.location.hash = "#fmt=${fmt}&bits=${bits}&mode=scalar"`);
    await new Promise((r) => setTimeout(r, 60));
    scalars.push(await scrapeScalar(fmt));
  }

  await evalJson(`document.getElementById("preset-q4k").click()`);
  await new Promise((r) => setTimeout(r, 60));
  await evalJson(`document.getElementById("q4k-load-golden").click()`);
  const q4k = JSON.parse(await evalJson(`document.getElementById("q4k-weights-sample").dataset.q4kJson`));
  await evalJson(`document.getElementById("mx-nan").click()`);
  assert.equal(await evalJson(`document.querySelectorAll("#mx-grid .mx-cell.nan").length`), 32);

  // Scrape live DOM 256-way FP8 dot summary + stall diagnosis for both E4M3 and E5M2
  const dot256 = [];
  for (const fmtId of ["4", "5"]) {
    await evalJson(`document.querySelector('.dot-fmt-btn[data-fmt-id="${fmtId}"]').click()`);
    await new Promise((r) => setTimeout(r, 30));
    const entry = JSON.parse(await evalJson(`document.getElementById("dot-summary").dataset.dotJson || "{}"`));
    entry.summaryText = await evalJson(`document.getElementById("dot-summary").textContent.trim()`);
    entry.diagnosisText = await evalJson(`document.getElementById("dot-diagnosis").textContent.trim()`);
    dot256.push(entry);
  }

  fs.writeFileSync(ORACLE_OUT, JSON.stringify({ scalars, q4k, dot256 }, null, 2) + "\n");
  execFileSync("python3", ["-I", ORACLE_PY, ORACLE_OUT], { stdio: "inherit" });

  // Verify embedded-WOFF2 SVG plates >= 8% text headroom
  const plateChecks = [];
  for (const mode of ["light", "dark"]) {
    await page.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 740, deviceScaleFactor: 2, mobile: false });
    await page.send("Page.navigate", { url: `${baseUrl}/plate-${mode}.svg` });
    await evalJson("document.fonts.ready");
    await new Promise((r) => setTimeout(r, 90));
    const chk = await evalJson(`(() => {
      const nodes = Array.from(document.querySelectorAll("text[data-max-w]"));
      const tight = [];
      for (const n of nodes) {
        const maxW = Number(n.getAttribute("data-max-w"));
        const len = n.getComputedTextLength();
        if (len > maxW * 0.92) tight.push({ text: n.textContent.slice(0, 40), len: Math.round(len), maxW });
      }
      return { total: nodes.length, tight };
    })()`);
    assert.ok(chk.total > 20);
    assert.equal(chk.tight.length, 0, `SVG plate ${mode} tight text (<8% headroom): ${JSON.stringify(chk.tight)}`);
    if (SHOTS_DIR) {
      const png = await page.send("Page.captureScreenshot", { format: "png" });
      fs.writeFileSync(path.join(SHOTS_DIR, `plate-${mode}-1280x740.png`), Buffer.from(png.data, "base64"));
    }
    plateChecks.push({ mode, ...chk });
  }

  const out = { ok: true, statesVerified: report.length, oracleScalars: scalars.length, plateChecks, report };
  if (REPORT_OUT) fs.writeFileSync(REPORT_OUT, JSON.stringify(out, null, 2) + "\n");
  console.log(JSON.stringify(out, null, 2));
} finally {
  await close();
  server.close();
}
