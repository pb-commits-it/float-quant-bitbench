import { FORMAT_META, FormatSlug } from "./url_state";
import { DecodedScalarJson } from "./wasm";

export interface BitGridCallbacks {
  onToggleBit(bitIndex: number): void;
  onSetBit(bitIndex: number, value: 0 | 1): void;
}

function classifyBit(
  fmt: FormatSlug,
  bitIdx: number,
  width: number,
  dec: DecodedScalarJson,
  bits: bigint
): { role: "sign" | "exp" | "regime" | "mant"; roleLabel: string; drift: boolean } {
  let role: "sign" | "exp" | "regime" | "mant" = "mant";
  let roleLabel = "Mantissa";

  if (fmt === "mxfp4") {
    if (bitIdx >= 4) {
      role = "exp";
      roleLabel = "E8M0 scale";
    } else if (bitIdx === 3) {
      role = "sign";
      roleLabel = "E2M1 sign";
    } else if (bitIdx >= 1) {
      role = "exp";
      roleLabel = "E2M1 exp";
    } else {
      role = "mant";
      roleLabel = "E2M1 mant";
    }
    const scale = Number((bits >> 4n) & 0xffn);
    const drift = scale === 0xff && bitIdx >= 4;
    return { role, roleLabel, drift };
  }

  if (fmt === "posit16") {
    if (bitIdx === 15) {
      role = "sign";
      roleLabel = "Sign";
    } else if (dec.posit_layout && dec.posit_layout.regime_bits > 0) {
      const fromTop = 14 - bitIdx;
      if (fromTop < dec.posit_layout.regime_bits) {
        role = "regime";
        roleLabel = "Regime";
      } else if (fromTop < dec.posit_layout.regime_bits + dec.posit_layout.exp_bits) {
        role = "exp";
        roleLabel = "Exponent";
      } else {
        role = "mant";
        roleLabel = "Fraction";
      }
    }
    const drift = dec.category === "NaR" && bitIdx === 15;
    return { role, roleLabel, drift };
  }

  const meta = FORMAT_META[fmt];
  if (bitIdx === width - 1) {
    role = "sign";
    roleLabel = "Sign";
  } else if (bitIdx >= meta.mantBits) {
    role = "exp";
    roleLabel = "Exponent";
  } else {
    role = "mant";
    roleLabel = "Mantissa";
  }

  // Highlight genuinely anomalous / drifted bits only:
  // 1) FP64 0.1+0.2 drifting bit 2 (0x3fd3333333333334 vs 0x3fd3333333333333)
  // 2) OCP E4M3 max-finite saturation edge (0x7E/0xFE bit 0 -> NaN)
  // 3) Active NaN / Infinity exponent or LSB bits
  let drift = false;
  if (fmt === "fp64" && bits === 0x3fd3333333333334n && bitIdx === 2) {
    drift = true;
  } else if (fmt === "e4m3" && (bits === 0x7en || bits === 0xfen) && bitIdx === 0) {
    drift = true;
  } else if (dec.category === "NaN" && bitIdx === 0) {
    drift = true;
  } else if (dec.category === "Infinity" && bitIdx === meta.mantBits) {
    drift = true;
  }

  return { role, roleLabel, drift };
}

export function renderBitGrid(
  container: HTMLElement,
  fmt: FormatSlug,
  bits: bigint,
  dec: DecodedScalarJson,
  cb: BitGridCallbacks,
  focusBitIndex?: number
): void {
  const width = FORMAT_META[fmt].width;
  container.className = `bit-strip cols-${width}`;
  container.replaceChildren();

  const buttons: HTMLButtonElement[] = [];
  const activeFocus =
    focusBitIndex !== undefined && focusBitIndex >= 0 && focusBitIndex < width
      ? focusBitIndex
      : width - 1;

  for (let i = width - 1; i >= 0; i--) {
    const val = ((bits >> BigInt(i)) & 1n) === 1n ? 1 : 0;
    const { role, roleLabel, drift } = classifyBit(fmt, i, width, dec, bits);
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `bit-cell ${role}${drift ? " drift" : ""}`;
    btn.dataset.bitIndex = String(i);
    btn.tabIndex = i === activeFocus ? 0 : -1;
    btn.setAttribute("aria-pressed", String(val === 1));

    const srPrefix = document.createElement("span");
    srPrefix.className = "sr-only";
    srPrefix.textContent = `Bit ${i} (${roleLabel}${drift ? ", anomalous" : ""}): `;
    const valSpan = document.createElement("span");
    valSpan.textContent = String(val);
    const idxSmall = document.createElement("small");
    idxSmall.setAttribute("aria-hidden", "true");
    idxSmall.textContent = String(i);
    btn.append(srPrefix, valSpan, idxSmall);

    const moveFocus = (targetIdx: number) => {
      for (let j = 0; j < buttons.length; j++) {
        buttons[j].tabIndex = j === targetIdx ? 0 : -1;
      }
      buttons[targetIdx].focus();
    };

    btn.addEventListener("click", () => cb.onToggleBit(i));
    btn.addEventListener("focus", () => {
      const pos = width - 1 - i;
      for (let j = 0; j < buttons.length; j++) {
        buttons[j].tabIndex = j === pos ? 0 : -1;
      }
    });
    btn.addEventListener("keydown", (ev) => {
      const pos = width - 1 - i;
      if (ev.key === "ArrowRight" && pos + 1 < buttons.length) {
        ev.preventDefault();
        moveFocus(pos + 1);
      } else if (ev.key === "ArrowLeft" && pos > 0) {
        ev.preventDefault();
        moveFocus(pos - 1);
      } else if (ev.key === "Home") {
        ev.preventDefault();
        moveFocus(0);
      } else if (ev.key === "End") {
        ev.preventDefault();
        moveFocus(buttons.length - 1);
      } else if (ev.key === "0") {
        ev.preventDefault();
        cb.onSetBit(i, 0);
      } else if (ev.key === "1") {
        ev.preventDefault();
        cb.onSetBit(i, 1);
      }
    });

    buttons.push(btn);
    container.appendChild(btn);
  }

  if (focusBitIndex !== undefined) {
    const pos = width - 1 - activeFocus;
    if (buttons[pos]) buttons[pos].focus();
  }
}
