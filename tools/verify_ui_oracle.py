#!/usr/bin/env python3
"""Independent Python fractions/decimal oracle verifying exact decimals, ULP neighbors, MXFP4, and Q4_K.

Derives every expected decimal, ULP neighbor bit pattern, ULP distance, and Q4_K weight purely
from raw bit patterns using Python's `fractions.Fraction`, `decimal.Decimal`, and `struct`
(never trusting Rust-computed neighbors, and never relying on `assert` so `python3 -O` cannot skip checks).
"""
from __future__ import annotations

import decimal
import json
import math
import struct
import sys
from fractions import Fraction

decimal.getcontext().prec = 2000

SPECS: dict[str, tuple[int, int, int, bool]] = {
    "fp64": (11, 52, 1023, True),
    "fp32": (8, 23, 127, True),
    "fp16": (5, 10, 15, True),
    "bf16": (8, 7, 127, True),
    "e4m3": (4, 3, 7, False),
    "e5m2": (5, 2, 15, True),
}
WIDTHS = {"fp64": 64, "fp32": 32, "fp16": 16, "bf16": 16, "e4m3": 8, "e5m2": 8, "mxfp4": 12, "posit16": 16}


def require(cond: bool, msg: str) -> None:
    if not cond:
        raise SystemExit(f"ORACLE FAIL: {msg}")


def fmt_hex(fmt: str, bits: int) -> str:
    nibbles = (WIDTHS[fmt] + 3) // 4
    return f"0x{bits:0{nibbles}x}"


def dyadic_to_exact_decimal(neg: bool, num: int, exp2: int) -> str:
    if num == 0:
        return "-0" if neg else "0"
    val = Fraction(num, 1) * (Fraction(1, 2) ** (-exp2) if exp2 < 0 else Fraction(2**exp2, 1))
    d = decimal.Decimal(val.numerator) / decimal.Decimal(val.denominator)
    s = format(d, "f")
    if "." in s:
        s = s.rstrip("0").rstrip(".")
    return ("-" + s) if neg else s


def decode_any(fmt: str, bits: int) -> tuple[str, Fraction | None, str]:
    if fmt == "mxfp4":
        scale = (bits >> 4) & 0xFF
        if scale == 0xFF:
            return ("NaN", None, "NaN")
        e2m1 = bits & 0x0F
        neg, exp, mant = bool((e2m1 >> 3) & 1), (e2m1 >> 1) & 0x3, e2m1 & 0x1
        scale_exp = scale - 127
        if exp == 0:
            if mant == 0:
                return ("Zero", Fraction(0), "-0" if neg else "0")
            e2 = -1 + scale_exp
            cls = "Subnormal" if scale == 0 else "Normal"
            f = Fraction(-1 if neg else 1, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
            return (cls, f, dyadic_to_exact_decimal(neg, 1, e2))
        sig, e2 = 2 + mant, (exp - 2) + scale_exp
        f = Fraction(-sig if neg else sig, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
        return ("Normal", f, dyadic_to_exact_decimal(neg, sig, e2))
    if fmt == "posit16":
        b = bits & 0xFFFF
        if b == 0:
            return ("Zero", Fraction(0), "0")
        if b == 0x8000:
            return ("NaR", None, "NaR")
        neg = bool(b & 0x8000)
        mag = (-b) & 0xFFFF if neg else b
        r_bit = (mag >> 14) & 1
        m = 0
        for idx in range(14, -1, -1):
            if ((mag >> idx) & 1) == r_bit:
                m += 1
            else:
                break
        k = m - 1 if r_bit == 1 else -m
        rem = 15 - min(m + 1, 15)
        eb = (mag >> (rem - 1)) & 1 if rem >= 1 else 0
        fb = max(0, rem - 1)
        frac = mag & ((1 << fb) - 1)
        sig, e2 = (1 << fb) | frac, 2 * k + eb - fb
        f = Fraction(-sig if neg else sig, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
        return ("Normal", f, dyadic_to_exact_decimal(neg, sig, e2))
    eb, mb, bias, has_inf = SPECS[fmt]
    mask = (1 << (1 + eb + mb)) - 1
    b = bits & mask
    neg, exp, frac = bool((b >> (eb + mb)) & 1), (b >> mb) & ((1 << eb) - 1), b & ((1 << mb) - 1)
    exp_mask, mant_mask = (1 << eb) - 1, (1 << mb) - 1
    if exp == 0:
        if frac == 0:
            return ("Zero", Fraction(0), "-0" if neg else "0")
        e2 = 1 - bias - mb
        f = Fraction(-frac if neg else frac, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
        return ("Subnormal", f, dyadic_to_exact_decimal(neg, frac, e2))
    if exp == exp_mask:
        if not has_inf:
            if frac == mant_mask:
                return ("NaN", None, "NaN")
            sig, e2 = (1 << mb) | frac, exp - bias - mb
            f = Fraction(-sig if neg else sig, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
            return ("Normal", f, dyadic_to_exact_decimal(neg, sig, e2))
        return ("Infinity", None, "-Infinity" if neg else "+Infinity") if frac == 0 else ("NaN", None, "NaN")
    sig, e2 = (1 << mb) | frac, exp - bias - mb
    f = Fraction(-sig if neg else sig, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
    return ("Normal", f, dyadic_to_exact_decimal(neg, sig, e2))


def oracle_neighbors(fmt: str, bits: int) -> tuple[int | None, int | None]:
    cls, _, _ = decode_any(fmt, bits)
    if cls in ("Infinity", "NaN", "NaR"):
        return (None, None)
    if fmt == "posit16":
        s = bits - 0x10000 if bits >= 0x8000 else bits
        prev_b = ((s - 1) & 0xFFFF) if s > -32767 else None
        next_b = ((s + 1) & 0xFFFF) if s < 32767 else None
        return (prev_b, next_b)
    if fmt == "mxfp4":
        scale, e2m1 = (bits >> 4) & 0xFF, bits & 0x0F
        prefix = scale << 4
        neg, mag = bool(e2m1 & 0x8), e2m1 & 0x7
        if mag == 0:
            return (prefix | 0x9, prefix | 0x1)
        if neg:
            return ((prefix | 0x8 | (mag + 1)) if mag < 7 else None, prefix if mag == 1 else (prefix | 0x8 | (mag - 1)))
        return (prefix if mag == 1 else (prefix | (mag - 1)), (prefix | (mag + 1)) if mag < 7 else None)
    eb, mb, _, has_inf = SPECS[fmt]
    sign_bit = 1 << (eb + mb)
    max_mag = (((1 << eb) - 1) << mb | ((1 << mb) - 2)) if not has_inf else ((((1 << eb) - 2) << mb) | ((1 << mb) - 1))
    mag = bits & (sign_bit - 1)
    neg = bool(bits & sign_bit)
    if mag == 0:
        return (sign_bit | 1, 1)
    if neg:
        return ((sign_bit | (mag + 1)) if mag < max_mag else None, 0 if mag == 1 else (sign_bit | (mag - 1)))
    return (0 if mag == 1 else (mag - 1), (mag + 1) if mag < max_mag else None)


def decode_q4k_weights(raw: bytes) -> list[float]:
    require(len(raw) == 144, f"Q4_K block must be 144 bytes, got {len(raw)}")
    _, d_f, _ = decode_any("fp16", int.from_bytes(raw[0:2], "little"))
    _, dmin_f, _ = decode_any("fp16", int.from_bytes(raw[2:4], "little"))
    d, dmin = float(d_f) if d_f is not None else float("nan"), float(dmin_f) if dmin_f is not None else float("nan")
    sc_b, qs = raw[4:16], raw[16:144]
    out = [0.0] * 256
    for g in range(4):
        for half in (0, 1):
            j = 2 * g + half
            if j < 4:
                sc, mn = sc_b[j] & 63, sc_b[j + 4] & 63
            else:
                sc = (sc_b[j + 4] & 0xF) | ((sc_b[j - 4] >> 6) << 4)
                mn = (sc_b[j + 4] >> 4) | ((sc_b[j] >> 6) << 4)
            for l in range(32):
                q = (qs[32 * g + l] & 0xF) if half == 0 else (qs[32 * g + l] >> 4)
                out[64 * g + half * 32 + l] = d * sc * q - dmin * mn
    return out


MASK64 = (1 << 64) - 1


def _splitmix64(z: int) -> int:
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK64
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK64
    return (z ^ (z >> 31)) & MASK64


def round_ieee_fraction(fmt: str, fx: Fraction, saturate: bool = False) -> Fraction | None:
    if fx == 0:
        return Fraction(0)
    eb, mb, bias, has_inf = SPECS[fmt]
    neg = fx < 0
    ax = -fx if neg else fx
    num, den = ax.numerator, ax.denominator
    e = num.bit_length() - den.bit_length()
    if (num << (-e) if e < 0 else num) < (den << e if e > 0 else den):
        e -= 1
    e_min = 1 - bias
    e_max = ((1 << eb) - 1 - bias) if not has_inf else ((1 << eb) - 2 - bias)
    q_exp = max(e, e_min) - mb
    scaled = ax * (Fraction(1 << (-q_exp), 1) if q_exp < 0 else Fraction(1, 1 << q_exp))
    q = scaled.numerator // scaled.denominator
    rem = scaled - q
    if rem > Fraction(1, 2) or (rem == Fraction(1, 2) and (q & 1) == 1):
        q += 1
    mag = Fraction(q, 1) * (Fraction(1, 1 << (-q_exp)) if q_exp < 0 else Fraction(1 << q_exp, 1))
    max_mant = ((1 << mb) - 2) if not has_inf else ((1 << mb) - 1)
    max_finite = Fraction((1 << mb) | max_mant, 1) * (
        Fraction(1 << (e_max - mb), 1) if e_max >= mb else Fraction(1, 1 << (mb - e_max))
    )
    if mag > max_finite:
        if saturate:
            mag = max_finite
        else:
            return None
    return -mag if neg else mag


def oracle_fp8_dot256(fmt: str, seed: int) -> dict[str, object]:
    require(fmt in ("e4m3", "e5m2"), f"unsupported dot256 format: {fmt}")
    st = (seed ^ 0xA0761D6478BD642F) & MASK64
    a_vals: list[Fraction] = []
    b_vals: list[Fraction] = []
    for i in range(256):
        st = (st + 0x9E3779B97F4A7C15) & MASK64
        z1 = _splitmix64(st)
        st = (st + 0x9E3779B97F4A7C15) & MASK64
        z2 = _splitmix64(st)
        if i == 0:
            va, vb = 16.0, 16.0
        elif i == 255:
            va, vb = -16.0, 16.0
        else:
            va = ((z1 >> 40) / 16777216.0 - 0.35) * 3.0
            vb = ((z2 >> 40) / 16777216.0 - 0.35) * 3.0
        qa = round_ieee_fraction(fmt, Fraction(va), saturate=True)
        qb = round_ieee_fraction(fmt, Fraction(vb), saturate=True)
        require(qa is not None and qb is not None, f"dot256 input encoding failed at {i}")
        a_vals.append(qa)
        b_vals.append(qb)

    exact = Fraction(0)
    fp8_acc: Fraction | None = Fraction(0)
    fp16_acc: Fraction | None = Fraction(0)
    fp32_acc: Fraction | None = Fraction(0)

    run_val = Fraction(0)
    run_after = 0
    run_len = 0
    run_max_prod = Fraction(0)

    best_val = Fraction(0)
    best_after = 0
    best_len = 0
    best_max_prod = Fraction(0)
    best_cancel = Fraction(0)

    for i in range(256):
        prod = a_vals[i] * b_vals[i]
        exact += prod
        pq8 = round_ieee_fraction(fmt, prod, saturate=False)
        nxt8 = None if (fp8_acc is None or pq8 is None) else round_ieee_fraction(fmt, fp8_acc + pq8, saturate=False)
        if fp8_acc is not None and fp8_acc != 0 and nxt8 == fp8_acc and pq8 is not None:
            if run_len == 0:
                run_val = fp8_acc
                run_after = i
                run_len = 1
                run_max_prod = abs(pq8)
            else:
                run_len += 1
                if abs(pq8) > run_max_prod:
                    run_max_prod = abs(pq8)
        else:
            if run_len > best_len:
                best_val = run_val
                best_after = run_after
                best_len = run_len
                best_max_prod = run_max_prod
                best_cancel = pq8 if pq8 is not None else Fraction(0)
            run_len = 0
        fp8_acc = nxt8

        pq16 = round_ieee_fraction("fp16", prod, saturate=False)
        fp16_acc = None if (fp16_acc is None or pq16 is None) else round_ieee_fraction("fp16", fp16_acc + pq16, saturate=False)
        pq32 = round_ieee_fraction("fp32", prod, saturate=False)
        fp32_acc = None if (fp32_acc is None or pq32 is None) else round_ieee_fraction("fp32", fp32_acc + pq32, saturate=False)

    if run_len > best_len:
        best_val = run_val
        best_after = run_after
        best_len = run_len
        best_max_prod = run_max_prod
        best_cancel = Fraction(0)

    stall_ulp = 0.0
    stall_min_step = 0.0
    if best_len > 0:
        # Find exact bit pattern of best_val in fmt and compute neighbor spacing via oracle_neighbors
        stall_bits = None
        for b in range(256):
            _, f_val, _ = decode_any(fmt, b)
            if f_val == best_val:
                stall_bits = b
                break
        require(stall_bits is not None, f"could not locate stall value {best_val} in {fmt}")
        p_bits, n_bits = oracle_neighbors(fmt, stall_bits)
        neg = best_val < 0
        ulp_nb = p_bits if neg else n_bits
        if ulp_nb is None:
            ulp_nb = n_bits if neg else p_bits
        require(ulp_nb is not None, f"no neighbor for stall value in {fmt}")
        _, ulp_frac, _ = decode_any(fmt, ulp_nb)
        require(ulp_frac is not None, "non-finite ULP neighbor")
        stall_ulp = float(abs(ulp_frac - best_val))
        half_steps: list[float] = []
        for nb in (p_bits, n_bits):
            if nb is not None:
                _, nf, _ = decode_any(fmt, nb)
                if nf is not None:
                    half_steps.append(float(abs(nf - best_val) / 2))
        stall_min_step = min(half_steps) if half_steps else 0.0

    require(fp8_acc is not None and fp16_acc is not None and fp32_acc is not None, f"{fmt} dot256 became non-finite")
    return {
        "exact": float(exact),
        "fp8_acc": float(fp8_acc),
        "fp16_acc": float(fp16_acc),
        "fp32_acc": float(fp32_acc),
        "fp8_abs_err": float(abs(fp8_acc - exact)),
        "fp16_abs_err": float(abs(fp16_acc - exact)),
        "fp32_abs_err": float(abs(fp32_acc - exact)),
        "fp8_stall_value": float(best_val),
        "fp8_stall_after_terms": best_after,
        "fp8_stall_ulp": stall_ulp,
        "fp8_stall_min_step": stall_min_step,
        "fp8_swamped_terms": best_len,
        "fp8_max_swamped_prod": float(best_max_prod),
        "fp8_cancel_term": float(best_cancel),
    }


def verify_capture(capture_path: str) -> None:
    # Verify IEEE 754 0.1 + 0.2 raw bits directly via Python struct
    sum_bits = struct.unpack("<Q", struct.pack("<d", 0.1 + 0.2))[0]
    require(sum_bits == 0x3FD3333333333334, f"IEEE 0.1+0.2 bits unexpected: 0x{sum_bits:016x}")

    data = json.loads(open(capture_path, "r", encoding="utf-8").read())
    scalars = data["scalars"]
    require(len(scalars) >= 7, f"expected >= 7 scalar checks, got {len(scalars)}")
    seen: dict[tuple[str, str], str] = {}

    for item in scalars:
        fmt, raw_hex = item["fmt"], item["raw_hex"].lower()
        bits = int(raw_hex, 16)
        exp_cls, exp_frac, exp_dec = decode_any(fmt, bits)
        require(item["category"] == exp_cls, f"{fmt} {raw_hex}: cat {item['category']} != {exp_cls}")
        require(item["exact_decimal"] == exp_dec, f"{fmt} {raw_hex}: exact_decimal mismatch")
        seen[(fmt, raw_hex)] = exp_dec

        exp_p, exp_n = oracle_neighbors(fmt, bits)
        exp_p_hex = fmt_hex(fmt, exp_p) if exp_p is not None else ""
        exp_n_hex = fmt_hex(fmt, exp_n) if exp_n is not None else ""
        got_p = (item.get("prev_bits") or "").lower()
        got_n = (item.get("next_bits") or "").lower()
        require(got_p == exp_p_hex, f"{fmt} {raw_hex}: prev_bits {got_p!r} != {exp_p_hex!r}")
        require(got_n == exp_n_hex, f"{fmt} {raw_hex}: next_bits {got_n!r} != {exp_n_hex!r}")

        if exp_frac is not None:
            neg = exp_dec.startswith("-")
            n_bits = exp_p if neg else exp_n
            if n_bits is None:
                n_bits = exp_n if neg else exp_p
            require(n_bits is not None, f"{fmt} {raw_hex}: no finite neighbor")
            _, n_frac, _ = decode_any(fmt, n_bits)
            require(n_frac is not None, f"{fmt} {raw_hex}: neighbor decoded non-finite")
            exp_ulp = float(abs(n_frac - exp_frac))
            got_ulp = float(item["ulp_raw"])
            require(math.isclose(got_ulp, exp_ulp, rel_tol=1e-12, abs_tol=0.0), f"{fmt} {raw_hex}: ULP {got_ulp} != {exp_ulp}")
        else:
            require(item["ulp_raw"] in ("null", None, ""), f"{fmt} {raw_hex}: non-finite ULP must be null")

    # Verify required pinned vectors were actually present and matched exact expected values
    pinned = [
        ("fp64", "0x3fd3333333333334", "0.3000000000000000444089209850062616169452667236328125"),
        ("e4m3", "0x7e", "448"),
        ("e4m3", "0x7f", "NaN"),
        ("mxfp4", "0xff2", "NaN"),
    ]
    for fmt, hx, expected in pinned:
        require((fmt, hx) in seen, f"missing pinned vector ({fmt}, {hx})")
        require(seen[(fmt, hx)] == expected, f"pinned ({fmt}, {hx}) got {seen[(fmt, hx)]!r} != {expected!r}")
    require(("fp64", "0x0000000000000001") in seen and len(seen[("fp64", "0x0000000000000001")]) == 1076, "missing/bad 2^-1074 (1,076 chars)")
    require(("fp32", "0x00000001") in seen and len(seen[("fp32", "0x00000001")]) == 151, "missing/bad 2^-149 (151 chars)")
    require(("posit16", "0x0001") in seen, "missing Posit16 minpos 0x0001")

    q4k = data["q4k"]
    exp_w = decode_q4k_weights(bytes.fromhex(q4k["rawHex"]))
    for key, idx in [("w0", 0), ("w32", 32), ("w128", 128), ("w160", 160), ("w223", 223), ("w255", 255)]:
        got = float(q4k["sample"][key])
        require(math.isclose(got, exp_w[idx], rel_tol=1e-6, abs_tol=1e-6), f"Q4_K {key}: {got} != {exp_w[idx]}")

    dot_cases = data.get("dot256")
    require(isinstance(dot_cases, list) and len(dot_cases) >= 2, "missing dot256 captures (expected e4m3 and e5m2)")
    seen_dot_fmts: set[str] = set()
    for item in dot_cases:
        fmt = item["fmt"]
        seed = int(item.get("seed", 42))
        exp = oracle_fp8_dot256(fmt, seed)
        seen_dot_fmts.add(fmt)
        for k in (
            "exact",
            "fp8_acc",
            "fp16_acc",
            "fp32_acc",
            "fp8_abs_err",
            "fp16_abs_err",
            "fp32_abs_err",
            "fp8_stall_value",
            "fp8_stall_ulp",
            "fp8_stall_min_step",
            "fp8_max_swamped_prod",
            "fp8_cancel_term",
        ):
            require(k in item and item[k] is not None, f"dot256 {fmt}: missing field {k}")
            require(
                math.isclose(float(item[k]), float(exp[k]), rel_tol=1e-12, abs_tol=1e-12),
                f"dot256 {fmt} {k}: {item[k]} != {exp[k]}",
            )
        for k in ("fp8_stall_after_terms", "fp8_swamped_terms"):
            require(k in item and int(item[k]) == int(exp[k]), f"dot256 {fmt} {k}: {item.get(k)} != {exp[k]}")
        # Verify the exact root cause for seed=42: accumulator stalls at 256 after 1 term and cancels to 0
        if seed == 42:
            require(float(exp["fp8_acc"]) == 0.0, f"dot256 {fmt}: expected fp8_acc == 0.0")
            require(float(exp["fp8_stall_value"]) == 256.0, f"dot256 {fmt}: expected stall at 256.0")
            require(int(exp["fp8_stall_after_terms"]) == 1, f"dot256 {fmt}: expected stall after 1 term")
            require(int(exp["fp8_swamped_terms"]) == 254, f"dot256 {fmt}: expected 254 swamped terms")
        # If scraped from live DOM, verify the plain-language UI readout matches the oracle
        if "summaryText" in item or "diagnosisText" in item:
            summary_txt = str(item.get("summaryText", ""))
            diag_txt = str(item.get("diagnosisText", ""))
            require("FP8 acc=0" in summary_txt, f"dot256 {fmt} UI summary missing 'FP8 acc=0': {summary_txt!r}")
            ulp_str = f"{int(exp['fp8_stall_ulp'])}"
            min_step_str = f"{int(exp['fp8_stall_min_step'])}"
            expected_prefix = (
                f"FP8 accumulator stalls at 256 after 1 term because ULP(256)={ulp_str} "
                f"swamps 254 terms"
            )
            require(expected_prefix in diag_txt, f"dot256 {fmt} UI diagnosis mismatch: {diag_txt!r}")
            require(
                f"< {min_step_str})" in diag_txt and "cancels to 0" in diag_txt,
                f"dot256 {fmt} UI diagnosis missing threshold/cancellation: {diag_txt!r}",
            )
    require({"e4m3", "e5m2"}.issubset(seen_dot_fmts), f"dot256 must verify both e4m3 and e5m2, got {seen_dot_fmts}")

    print(
        f"verify_ui_oracle.py: PASS ({len(scalars)} scalars + independent neighbors + pinned vectors + 144 B Q4_K + {len(dot_cases)} FP8 dot256 stall diagnoses verified)"
    )


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: verify_ui_oracle.py <ui-oracle-capture.json>")
    verify_capture(sys.argv[1])
