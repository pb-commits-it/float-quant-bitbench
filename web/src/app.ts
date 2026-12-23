import { renderBitGrid } from "./bitgrid";
import { renderNumberLine } from "./numberline";
import { BlockQuantController } from "./q4k_inspector";
import {
  AppState,
  decodeHash,
  DEFAULT_STATE,
  encodeHash,
  FORMAT_META,
  FormatSlug,
  maskBits,
  ROUND_IDS,
  RoundSlug,
} from "./url_state";
import { BitbenchWasm, DecodedScalarJson } from "./wasm";

function readStoredTheme(): string | null {
  try {
    return window.localStorage.getItem("fqb-theme");
  } catch {
    return null;
  }
}

function storeTheme(theme: string): void {
  try {
    window.localStorage.setItem("fqb-theme", theme);
  } catch {
    // Ignore blocked storage
  }
}

function applyTheme(theme: "light" | "dark"): void {
  document.documentElement.setAttribute("data-theme", theme);
  const btn = document.getElementById("theme-toggle");
  if (btn) btn.textContent = theme === "dark" ? "Theme: Cyanotype Night" : "Theme: Bone Light";
}

function compactExact(exact: string): { short: string; isLong: boolean } {
  if (exact.length <= 58) return { short: exact, isLong: false };
  return { short: `${exact.slice(0, 26)}...${exact.slice(-18)} (${exact.length} chars)`, isLong: true };
}

function formatMetaLine(fmt: FormatSlug, dec: DecodedScalarJson): string {
  const m = FORMAT_META[fmt];
  if (fmt === "mxfp4") return `OCP MXFP4 · 8 E8M0 SCALE | 1 S | 2 E | 1 M · ${dec.raw_bits_hex}`;
  if (fmt === "posit16") {
    const p = dec.posit_layout;
    const lay = p ? `1 S | ${p.regime_bits} R (k=${p.regime_k}) | ${p.exp_bits} E | ${p.frac_bits} F` : "16-bit";
    return `POSIT16 (es=1, useed=4) · ${lay} · ${dec.raw_bits_hex}`;
  }
  return `${m.label} · 1 SIGN | ${m.expBits} EXP (BIAS ${m.bias}) | ${m.mantBits} MANTISSA · ${dec.raw_bits_hex}`;
}

function statusPillInfo(fmt: FormatSlug, bits: bigint, dec: DecodedScalarJson): { text: string; alert: boolean } {
  if (dec.category === "NaN") return { text: fmt === "mxfp4" ? "NaN · E8M0 = 0xFF scale poison" : "NaN · Not a Number", alert: true };
  if (dec.category === "NaR") return { text: "NaR · Posit Not a Real (0x8000)", alert: true };
  if (dec.category === "Infinity") return { text: dec.neg ? "-Infinity" : "+Infinity", alert: true };
  if (fmt === "e4m3" && (bits === 0x7en || bits === 0xfen)) {
    return { text: "MAX FINITE 448 · +1 LSB -> NaN (no Inf)", alert: true };
  }
  if (fmt === "fp64" && bits === 0x3fd3333333333334n) {
    return { text: "Normal · 0.1 + 0.2 (+4.44e-17 drift vs 0.3)", alert: true };
  }
  if (dec.category === "Subnormal") return { text: `Subnormal · ${dec.exact_len} decimal chars`, alert: false };
  return { text: dec.category === "Zero" ? (dec.neg ? "Negative Zero (-0)" : "Positive Zero (+0)") : "Normal", alert: false };
}

async function main(): Promise<void> {
  const qs = new URLSearchParams(window.location.search);
  if (qs.get("still") === "1") document.documentElement.setAttribute("data-still", "1");
  const paramTheme = qs.get("theme");
  const stored = readStoredTheme();
  const sysDark = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
  const initTheme: "light" | "dark" =
    paramTheme === "dark" || paramTheme === "light"
      ? paramTheme
      : stored === "dark" || stored === "light"
      ? stored
      : sysDark
      ? "dark"
      : "light";
  applyTheme(initTheme);

  document.getElementById("theme-toggle")?.addEventListener("click", () => {
    const next = document.documentElement.getAttribute("data-theme") === "dark" ? "light" : "dark";
    applyTheme(next);
    storeTheme(next);
  });

  const wasm = await BitbenchWasm.loadFromEmbedded();
  const blockCtrl = new BlockQuantController(wasm);
  function safeDecodeHash(hash: string): AppState {
    try {
      return decodeHash(hash);
    } catch {
      return { ...DEFAULT_STATE };
    }
  }

  let state: AppState = safeDecodeHash(window.location.hash);
  let scaleMode: "log" | "linear" = "log";
  let lastDecoded: DecodedScalarJson | null = null;
  let exactExpanded = false;

  const metaEl = document.getElementById("wasm-meta-footer");
  if (metaEl && wasm.meta) {
    const rawKiB = (wasm.meta.wasmRawBytes / 1024).toFixed(2);
    const embKiB = (wasm.meta.embeddedJsBytes / 1024).toFixed(2);
    const gzKiB = (wasm.meta.embeddedJsGzipBytes / 1024).toFixed(2);
    const brKiB = (wasm.meta.embeddedJsBrotliBytes / 1024).toFixed(2);
    metaEl.textContent = `WASM ${rawKiB} KiB raw · ${embKiB} KiB embedded JS (${gzKiB} KiB gz / ${brKiB} KiB br) · 0 external requests`;
  }

  function syncHash(): void {
    const next = encodeHash(state);
    if (window.location.hash !== next) history.replaceState(null, "", next);
  }

  function render(focusBit?: number): void {
    syncHash();
    const isScalar = state.mode === "scalar";
    const tabScalar = document.getElementById("mode-scalar");
    const tabBlock = document.getElementById("mode-block");
    if (tabScalar) {
      tabScalar.setAttribute("aria-selected", String(isScalar));
      tabScalar.tabIndex = isScalar ? 0 : -1;
    }
    if (tabBlock) {
      tabBlock.setAttribute("aria-selected", String(!isScalar));
      tabBlock.tabIndex = isScalar ? -1 : 0;
    }
    const pScalar = document.getElementById("pane-scalar");
    const pBlock = document.getElementById("pane-block");
    if (pScalar) pScalar.hidden = !isScalar;
    if (pBlock) pBlock.hidden = isScalar;

    document.getElementById("preset-0102")?.setAttribute("aria-pressed", String(isScalar && state.fmt === "fp64" && state.bits === 0x3fd3333333333334n));
    document.getElementById("preset-e4m3")?.setAttribute("aria-pressed", String(isScalar && state.fmt === "e4m3" && state.bits === 0x7en));
    document.getElementById("preset-q4k")?.setAttribute("aria-pressed", String(!isScalar));

    document.querySelectorAll<HTMLButtonElement>(".fmt-btn").forEach((b) => {
      b.setAttribute("aria-pressed", String(b.dataset.fmt === state.fmt));
    });
    document.querySelectorAll<HTMLButtonElement>(".rm-btn").forEach((b) => {
      b.setAttribute("aria-pressed", String(b.dataset.rm === state.rm));
    });
    document.getElementById("btn-ftz")?.setAttribute("aria-pressed", String(state.ftz));
    document.getElementById("btn-sat")?.setAttribute("aria-pressed", String(state.sat));
    document.getElementById("scale-log")?.setAttribute("aria-pressed", String(scaleMode === "log"));
    document.getElementById("scale-lin")?.setAttribute("aria-pressed", String(scaleMode === "linear"));

    const dec = wasm.decodeScalar(FORMAT_META[state.fmt].id, state.bits);
    lastDecoded = dec;

    const strip = document.getElementById("bit-strip");
    if (strip) {
      renderBitGrid(
        strip,
        state.fmt,
        state.bits,
        dec,
        {
          onToggleBit: (bitIdx) => {
            state.bits = maskBits(state.fmt, state.bits ^ (1n << BigInt(bitIdx)));
            render(bitIdx);
          },
          onSetBit: (bitIdx, val) => {
            const mask = 1n << BigInt(bitIdx);
            state.bits = maskBits(state.fmt, val === 1 ? state.bits | mask : state.bits & ~mask);
            render(bitIdx);
          },
        },
        focusBit
      );
    }

    const bitMeta = document.getElementById("bit-meta-label");
    if (bitMeta) bitMeta.textContent = formatMetaLine(state.fmt, dec);
    const pill = document.getElementById("bit-status-pill");
    if (pill) {
      const info = statusPillInfo(state.fmt, state.bits, dec);
      pill.textContent = info.text;
      pill.className = "status-pill " + (info.alert ? "alert" : "ok");
    }

    const roHex = document.getElementById("ro-hex");
    if (roHex) roHex.textContent = dec.raw_bits_hex;
    const roCat = document.getElementById("ro-cat");
    if (roCat) roCat.textContent = `Category: ${dec.category} · ${dec.bit_width}-bit`;

    const { short, isLong } = compactExact(dec.exact_decimal);
    const roDec = document.getElementById("ro-dec");
    if (roDec) {
      roDec.textContent = short;
      roDec.dataset.exactFull = dec.exact_decimal;
    }
    const expBtn = document.getElementById("toggle-exact") as HTMLButtonElement | null;
    const fullBox = document.getElementById("ro-dec-full");
    if (fullBox) {
      fullBox.textContent = dec.exact_decimal;
      fullBox.hidden = !(isLong && exactExpanded);
    }
    if (expBtn) {
      expBtn.hidden = !isLong;
      expBtn.textContent = exactExpanded ? "Collapse exact digits" : `Expand exact (${dec.exact_len} chars)`;
    }

    const ulpStr =
      dec.ulp_distance_f64 !== null && Number.isFinite(dec.ulp_distance_f64)
        ? dec.ulp_distance_f64.toExponential(6)
        : "N/A";
    const roUlp = document.getElementById("ro-ulp");
    if (roUlp) {
      roUlp.textContent = `ΔULP = ${ulpStr}`;
      roUlp.dataset.ulpRaw = dec.ulp_distance_f64 === null ? "null" : String(dec.ulp_distance_f64);
    }
    const roNeigh = document.getElementById("ro-neighbors");
    if (roNeigh) {
      roNeigh.textContent = `prev ${dec.prev_ulp_bits ?? "none"} · next ${dec.next_ulp_bits ?? "none"}`;
      roNeigh.dataset.prevBits = dec.prev_ulp_bits ?? "";
      roNeigh.dataset.nextBits = dec.next_ulp_bits ?? "";
    }

    const prevBtn = document.getElementById("ulp-prev") as HTMLButtonElement | null;
    const nextBtn = document.getElementById("ulp-next") as HTMLButtonElement | null;
    if (prevBtn) prevBtn.disabled = !dec.prev_ulp_bits;
    if (nextBtn) nextBtn.disabled = !dec.next_ulp_bits;

    const nlSvg = document.getElementById("numline-svg") as unknown as SVGSVGElement | null;
    const nlMeta = document.getElementById("numline-meta");
    if (nlSvg && nlMeta) renderNumberLine(nlSvg, nlMeta, state.fmt, dec, scaleMode);
  }

  const tabScalarBtn = document.getElementById("mode-scalar");
  const tabBlockBtn = document.getElementById("mode-block");
  const onTabKey = (ev: KeyboardEvent) => {
    if (ev.key === "ArrowRight" || ev.key === "ArrowLeft" || ev.key === "Home" || ev.key === "End") {
      ev.preventDefault();
      const nextScalar =
        ev.key === "Home" ? true : ev.key === "End" ? false : state.mode !== "scalar";
      state.mode = nextScalar ? "scalar" : "block";
      render();
      (nextScalar ? tabScalarBtn : tabBlockBtn)?.focus();
    }
  };
  tabScalarBtn?.addEventListener("click", () => { state.mode = "scalar"; render(); });
  tabBlockBtn?.addEventListener("click", () => { state.mode = "block"; render(); });
  tabScalarBtn?.addEventListener("keydown", onTabKey);
  tabBlockBtn?.addEventListener("keydown", onTabKey);
  document.getElementById("preset-0102")?.addEventListener("click", () => {
    state = { ...state, mode: "scalar", fmt: "fp64", bits: 0x3fd3333333333334n };
    exactExpanded = false;
    render();
  });
  document.getElementById("preset-e4m3")?.addEventListener("click", () => {
    state = { ...state, mode: "scalar", fmt: "e4m3", bits: 0x7en };
    exactExpanded = false;
    render();
  });
  document.getElementById("preset-q4k")?.addEventListener("click", () => {
    state = { ...state, mode: "block", demo: "q4k" };
    blockCtrl.runOutlierDemo(24.0, 0);
    render();
  });

  document.querySelectorAll<HTMLButtonElement>(".fmt-btn").forEach((b) => {
    b.addEventListener("click", () => {
      const nextFmt = b.dataset.fmt as FormatSlug;
      if (!Object.hasOwn(FORMAT_META, nextFmt)) return;
      const curVal = lastDecoded ? Number(lastDecoded.exact_decimal) : 1.0;
      const encoded = wasm.encodeScalar(
        FORMAT_META[nextFmt].id,
        Number.isFinite(curVal) ? curVal : 0.0,
        ROUND_IDS[state.rm],
        state.ftz,
        state.sat
      );
      state.fmt = nextFmt;
      state.bits = BigInt(encoded.raw_bits_hex);
      exactExpanded = false;
      render();
    });
  });

  document.querySelectorAll<HTMLButtonElement>(".rm-btn").forEach((b) => {
    b.addEventListener("click", () => {
      const rm = b.dataset.rm as RoundSlug;
      if (Object.hasOwn(ROUND_IDS, rm)) { state.rm = rm; render(); }
    });
  });
  document.getElementById("btn-ftz")?.addEventListener("click", () => { state.ftz = !state.ftz; render(); });
  document.getElementById("btn-sat")?.addEventListener("click", () => { state.sat = !state.sat; render(); });
  document.getElementById("scale-log")?.addEventListener("click", () => { scaleMode = "log"; render(); });
  document.getElementById("scale-lin")?.addEventListener("click", () => { scaleMode = "linear"; render(); });

  document.getElementById("ulp-prev")?.addEventListener("click", () => {
    if (lastDecoded?.prev_ulp_bits) { state.bits = BigInt(lastDecoded.prev_ulp_bits); render(); }
  });
  document.getElementById("ulp-next")?.addEventListener("click", () => {
    if (lastDecoded?.next_ulp_bits) { state.bits = BigInt(lastDecoded.next_ulp_bits); render(); }
  });
  document.getElementById("btn-min-sub")?.addEventListener("click", () => {
    state.bits = state.fmt === "mxfp4" ? 0x001n : 1n;
    exactExpanded = false;
    render();
  });
  document.getElementById("encode-btn")?.addEventListener("click", () => {
    const inp = document.getElementById("encode-input") as HTMLInputElement | null;
    const raw = (inp?.value || "").trim();
    if (!raw) return;
    try {
      if (/^0x_*[0-9a-f][0-9a-f_]*$/i.test(raw)) {
        const cleanHex = raw.replace(/_/g, "");
        if (cleanHex.length > 18) throw new RangeError("hex input exceeds 64 bits");
        state.bits = maskBits(state.fmt, BigInt(cleanHex));
        render();
        return;
      }
      const v = Number(raw);
      if (Number.isNaN(v) && !/^nan$/i.test(raw)) {
        throw new SyntaxError("invalid decimal or 0x hex value");
      }
      const enc = wasm.encodeScalar(FORMAT_META[state.fmt].id, v, ROUND_IDS[state.rm], state.ftz, state.sat);
      state.bits = BigInt(enc.raw_bits_hex);
      render();
    } catch (err) {
      const pill = document.getElementById("bit-status-pill");
      if (pill) {
        pill.textContent = `Encode input error: ${err instanceof Error ? err.message : String(err)}`;
        pill.className = "status-pill alert";
      }
    }
  });
  document.getElementById("toggle-exact")?.addEventListener("click", () => { exactExpanded = !exactExpanded; render(); });
  document.getElementById("copy-exact")?.addEventListener("click", () => {
    const btn = document.getElementById("copy-exact");
    if (lastDecoded && navigator.clipboard?.writeText) {
      navigator.clipboard.writeText(lastDecoded.exact_decimal).catch(() => {});
    }
    if (btn) {
      btn.textContent = "Copied";
      setTimeout(() => { btn.textContent = "Copy exact"; }, 1200);
    }
  });

  window.addEventListener("hashchange", () => {
    state = safeDecodeHash(window.location.hash);
    render();
  });

  render();
  document.body.dataset.wasmReady = "1";
}

main().catch((err) => {
  const pill = document.getElementById("bit-status-pill");
  if (pill) {
    pill.textContent = `Init error: ${String(err)}`;
    pill.className = "status-pill alert";
  }
});
