#!/usr/bin/env python3
"""Independent Python fractions/decimal oracle verifying bit-level exact decimals, ULP, MXFP4, and Q4_K.

Computes every expected exact decimal string and ULP distance purely from raw bits using
Python's standard-library `fractions.Fraction` and `decimal.Decimal` (no shared Rust logic).
"""
from __future__ import annotations

import decimal
import json
import math
import sys
from fractions import Fraction

decimal.getcontext().prec = 2000


def dyadic_to_exact_decimal(neg: bool, num: int, exp2: int) -> str:
    if num == 0:
        return "-0" if neg else "0"
    val = Fraction(num, 1) * (Fraction(1, 2) ** (-exp2) if exp2 < 0 else Fraction(2**exp2, 1))
    d = decimal.Decimal(val.numerator) / decimal.Decimal(val.denominator)
    s = format(d, "f")
    if "." in s:
        s = s.rstrip("0").rstrip(".")
    return ("-" + s) if neg else s


def ieee_decode(bits: int, exp_bits: int, mant_bits: int, bias: int, has_inf: bool) -> tuple[str, Fraction | None, str]:
    mask = (1 << (1 + exp_bits + mant_bits)) - 1
    b = bits & mask
    neg = bool((b >> (exp_bits + mant_bits)) & 1)
    exp_mask = (1 << exp_bits) - 1
    mant_mask = (1 << mant_bits) - 1
    exp = (b >> mant_bits) & exp_mask
    frac = b & mant_mask
    if exp == 0:
        if frac == 0:
            return ("Zero", Fraction(0), "-0" if neg else "0")
        e2 = 1 - bias - mant_bits
        f = Fraction(-frac if neg else frac, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
        return ("Subnormal", f, dyadic_to_exact_decimal(neg, frac, e2))
    if exp == exp_mask:
        if not has_inf:
            if frac == mant_mask:
                return ("NaN", None, "NaN")
            sig = (1 << mant_bits) | frac
            e2 = exp - bias - mant_bits
            f = Fraction(-sig if neg else sig, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
            return ("Normal", f, dyadic_to_exact_decimal(neg, sig, e2))
        if frac == 0:
            return ("Infinity", None, "-Infinity" if neg else "+Infinity")
        return ("NaN", None, "NaN")
    sig = (1 << mant_bits) | frac
    e2 = exp - bias - mant_bits
    f = Fraction(-sig if neg else sig, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
    return ("Normal", f, dyadic_to_exact_decimal(neg, sig, e2))


def mxfp4_decode(bits: int) -> tuple[str, Fraction | None, str]:
    scale = (bits >> 4) & 0xFF
    if scale == 0xFF:
        return ("NaN", None, "NaN")
    e2m1 = bits & 0x0F
    neg = bool((e2m1 >> 3) & 1)
    exp = (e2m1 >> 1) & 0x3
    mant = e2m1 & 0x1
    scale_exp = scale - 127
    if exp == 0:
        if mant == 0:
            return ("Zero", Fraction(0), "-0" if neg else "0")
        e2 = -1 + scale_exp
        cls = "Subnormal" if scale == 0 else "Normal"
        f = Fraction(-1 if neg else 1, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
        return (cls, f, dyadic_to_exact_decimal(neg, 1, e2))
    sig = 2 + mant
    e2 = (exp - 2) + scale_exp
    f = Fraction(-sig if neg else sig, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
    return ("Normal", f, dyadic_to_exact_decimal(neg, sig, e2))


def posit16_decode(bits: int) -> tuple[str, Fraction | None, str]:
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
    reg_bits = min(m + 1, 15)
    rem = 15 - reg_bits
    if rem >= 1:
        eb = (mag >> (rem - 1)) & 1
        fb = rem - 1
        frac = mag & ((1 << fb) - 1)
    else:
        eb, fb, frac = 0, 0, 0
    sig = (1 << fb) | frac
    e2 = 2 * k + eb - fb
    f = Fraction(-sig if neg else sig, 1) * (Fraction(1, 2) ** (-e2) if e2 < 0 else Fraction(2**e2, 1))
    return ("Normal", f, dyadic_to_exact_decimal(neg, sig, e2))


SPECS = {
    "fp64": (11, 52, 1023, True),
    "fp32": (8, 23, 127, True),
    "fp16": (5, 10, 15, True),
    "bf16": (8, 7, 127, True),
    "e4m3": (4, 3, 7, False),
    "e5m2": (5, 2, 15, True),
}


def decode_any(fmt: str, bits: int) -> tuple[str, Fraction | None, str]:
    if fmt == "mxfp4":
        return mxfp4_decode(bits)
    if fmt == "posit16":
        return posit16_decode(bits)
    eb, mb, bias, has_inf = SPECS[fmt]
    return ieee_decode(bits, eb, mb, bias, has_inf)


def decode_q4k_weights(raw: bytes) -> list[float]:
    assert len(raw) == 144
    _, d_f, _ = ieee_decode(int.from_bytes(raw[0:2], "little"), 5, 10, 15, True)
    _, dmin_f, _ = ieee_decode(int.from_bytes(raw[2:4], "little"), 5, 10, 15, True)
    d = float(d_f) if d_f is not None else float("nan")
    dmin = float(dmin_f) if dmin_f is not None else float("nan")
    sc_bytes = raw[4:16]
    qs = raw[16:144]

    def get_sm(j: int) -> tuple[int, int]:
        if j < 4:
            return (sc_bytes[j] & 63, sc_bytes[j + 4] & 63)
        sc = (sc_bytes[j + 4] & 0xF) | ((sc_bytes[j - 4] >> 6) << 4)
        mn = (sc_bytes[j + 4] >> 4) | ((sc_bytes[j] >> 6) << 4)
        return (sc, mn)

    out = [0.0] * 256
    for g in range(4):
        sc1, m1 = get_sm(2 * g)
        sc2, m2 = get_sm(2 * g + 1)
        for l in range(32):
            b = qs[32 * g + l]
            out[64 * g + l] = d * sc1 * (b & 0xF) - dmin * m1
            out[64 * g + 32 + l] = d * sc2 * (b >> 4) - dmin * m2
    return out


def verify_capture(capture_path: str) -> None:
    data = json.loads(open(capture_path, "r", encoding="utf-8").read())
    scalars = data["scalars"]
    assert len(scalars) >= 7, f"expected >= 7 scalar oracle checks, got {len(scalars)}"
    for item in scalars:
        fmt = item["fmt"]
        bits = int(item["raw_hex"], 16)
        exp_cls, exp_frac, exp_dec = decode_any(fmt, bits)
        assert item["category"] == exp_cls, f"{fmt} {item['raw_hex']}: cat {item['category']} != {exp_cls}"
        assert item["exact_decimal"] == exp_dec, (
            f"{fmt} {item['raw_hex']}: exact_decimal mismatch (len {len(item['exact_decimal'])} vs {len(exp_dec)})"
        )
        # Verify ULP distance independently from prev/next raw bit patterns when finite
        if exp_frac is not None:
            neg = item["exact_decimal"].startswith("-")
            neighbor_hex = item["prev_bits"] if neg else item["next_bits"]
            if not neighbor_hex:
                neighbor_hex = item["next_bits"] if neg else item["prev_bits"]
            assert neighbor_hex, f"{fmt} {item['raw_hex']}: missing finite ULP neighbor"
            _, n_frac, _ = decode_any(fmt, int(neighbor_hex, 16))
            assert n_frac is not None
            exp_ulp = float(abs(n_frac - exp_frac))
            got_ulp = float(item["ulp_raw"])
            assert math.isclose(got_ulp, exp_ulp, rel_tol=1e-12, abs_tol=0.0), (
                f"{fmt} {item['raw_hex']}: ULP {got_ulp} != {exp_ulp}"
            )
        else:
            assert item["ulp_raw"] in ("null", None, ""), f"{fmt} {item['raw_hex']}: non-finite ULP must be null"

    # Verify Q4_K golden/UI block weights independently from the raw 144 bytes
    q4k = data["q4k"]
    raw = bytes.fromhex(q4k["rawHex"])
    exp_w = decode_q4k_weights(raw)
    for key, idx in [("w0", 0), ("w32", 32), ("w128", 128), ("w160", 160), ("w223", 223), ("w255", 255)]:
        got = float(q4k["sample"][key])
        assert math.isclose(got, exp_w[idx], rel_tol=1e-6, abs_tol=1e-6), (
            f"Q4_K {key}: UI={got} != Python oracle={exp_w[idx]}"
        )

    print(f"verify_ui_oracle.py: PASS ({len(scalars)} scalar bit-vectors + 144 B Q4_K verified against independent Python Fractions/Decimal oracle)")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print("usage: verify_ui_oracle.py <ui-oracle-capture.json>", file=sys.stderr)
        sys.exit(2)
    verify_capture(sys.argv[1])
