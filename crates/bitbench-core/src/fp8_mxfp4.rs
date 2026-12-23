use crate::ieee::{decode_ieee, encode_ieee, neighbors_ieee, IeeeSpec};
use crate::rational::{round_shift_right, Dyadic, EncodeOpts};
use crate::ValueClass;

/// OCP FP8 v1.0 `E4M3FN`: 1 sign | 4 exp (bias 7) | 3 mantissa; no Inf, max=448.0, NaN=0x7F/0xFF.
pub const OCP_E4M3_SPEC: IeeeSpec = IeeeSpec {
    exp_bits: 4,
    mant_bits: 3,
    bias: 7,
    has_inf: false,
    max_finite_exp: 15,
    max_finite_mant: 6,
};

/// OCP FP8 v1.0 `E5M2`: 1 sign | 5 exp (bias 15) | 2 mantissa; IEEE Inf/NaN, max=57344.0.
pub const OCP_E5M2_SPEC: IeeeSpec = IeeeSpec {
    exp_bits: 5,
    mant_bits: 2,
    bias: 15,
    has_inf: true,
    max_finite_exp: 30,
    max_finite_mant: 3,
};

pub fn decode_e4m3(raw_bits: u64) -> (ValueClass, Option<Dyadic>) {
    decode_ieee(OCP_E4M3_SPEC, raw_bits)
}

pub fn encode_e4m3(d: Dyadic, opts: EncodeOpts) -> u64 {
    encode_ieee(OCP_E4M3_SPEC, d, opts)
}

pub fn neighbors_e4m3(raw_bits: u64) -> (Option<u64>, Option<u64>) {
    neighbors_ieee(OCP_E4M3_SPEC, raw_bits)
}

pub fn decode_e5m2(raw_bits: u64) -> (ValueClass, Option<Dyadic>) {
    decode_ieee(OCP_E5M2_SPEC, raw_bits)
}

pub fn encode_e5m2(d: Dyadic, opts: EncodeOpts) -> u64 {
    encode_ieee(OCP_E5M2_SPEC, d, opts)
}

pub fn neighbors_e5m2(raw_bits: u64) -> (Option<u64>, Option<u64>) {
    neighbors_ieee(OCP_E5M2_SPEC, raw_bits)
}

/// Decodes a 4-bit OCP `E2M1` element (no Inf, no NaN; exact values +/-{0, 0.5, 1, 1.5, 2, 3, 4, 6}).
pub fn decode_e2m1(nibble: u8) -> (ValueClass, Dyadic) {
    let n = nibble & 0x0F;
    let neg = (n & 0x08) != 0;
    let exp = ((n >> 1) & 0x03) as i32;
    let mant = u128::from(n & 0x01);
    if exp == 0 {
        if mant == 0 {
            (ValueClass::Zero { neg }, Dyadic::zero(neg))
        } else {
            // Subnormal: 1 * 2^(1 - 1 - 1) = 0.5
            (
                ValueClass::Subnormal,
                Dyadic {
                    neg,
                    sig: 1,
                    exp2: -1,
                },
            )
        }
    } else {
        // Normal: (2 + mant) * 2^(exp - 2)
        (
            ValueClass::Normal,
            Dyadic {
                neg,
                sig: 2 + mant,
                exp2: exp - 2,
            },
        )
    }
}

/// Decodes scalar `OcpMxFp4` packed as 12 bits: `bits[11..4] = E8M0 scale`, `bits[3..0] = E2M1`.
/// Per OCP MX v1.0 §5.4.1, `E8M0 == 0xFF` is `NaN` for every element (including `±0.0`).
pub fn decode_mxfp4_scalar(raw_bits: u64) -> (ValueClass, Option<Dyadic>) {
    let bits = raw_bits & 0x0FFF;
    let scale = ((bits >> 4) & 0xFF) as u8;
    let e2m1 = (bits & 0x0F) as u8;
    if scale == 0xFF {
        return (
            ValueClass::NaN {
                quiet: true,
                payload: 0,
            },
            None,
        );
    }
    let scale_exp = i32::from(scale) - 127;
    let (cls, elem) = decode_e2m1(e2m1);
    if elem.sig == 0 {
        (cls, Some(Dyadic::zero(elem.neg)))
    } else {
        (
            cls,
            Some(Dyadic {
                neg: elem.neg,
                sig: elem.sig,
                exp2: elem.exp2 + scale_exp,
            }),
        )
    }
}

/// Encodes an exact `Dyadic` to a 4-bit `E2M1` nibble at a fixed `E8M0` scale byte (`0x00..=0xFE`).
pub fn encode_e2m1_with_scale(d: Dyadic, scale_e8m0: u8, opts: EncodeOpts) -> u8 {
    let sign = if d.neg { 0x08u8 } else { 0u8 };
    if d.sig == 0 {
        return sign;
    }
    let scale_exp = i32::from(scale_e8m0) - 127;
    // Unscaled value is `d.sig * 2^(d.exp2 - scale_exp)`.
    let unscaled_exp = d.exp2 - scale_exp;
    let sig_bits = 128 - d.sig.leading_zeros();
    let e_msb = unscaled_exp + (sig_bits as i32) - 1;

    if e_msb < 0 {
        // Subnormal zone: quantum is 2^-1 (0.5).
        let shift = -1 - unscaled_exp;
        let q = if shift <= 0 {
            d.sig << ((-shift) as u32)
        } else {
            round_shift_right(d.neg, d.sig, shift as u32, opts.round_mode)
        };
        if q == 0 {
            return sign;
        } else if q == 1 {
            return if opts.ftz { sign } else { sign | 1 };
        } else {
            return sign | 0x02; // promoted to 1.0
        }
    }
    // Normal zone: target_lsb = e_msb - 1
    let target_lsb = e_msb - 1;
    let shift = target_lsb - unscaled_exp;
    let mut q = if shift <= 0 {
        d.sig << ((-shift) as u32)
    } else {
        round_shift_right(d.neg, d.sig, shift as u32, opts.round_mode)
    };
    let mut e_unbiased = e_msb;
    if q == 4 {
        q >>= 1;
        e_unbiased += 1;
    }
    let exp_f = e_unbiased + 1;
    let mant_f = (q as u8) & 1;
    if exp_f > 3 {
        // E2M1 has no Inf/NaN; clamp to max magnitude +/-6.0 (0b0111).
        sign | 0x07
    } else {
        sign | ((exp_f as u8) << 1) | mant_f
    }
}

/// Encodes a finite `Dyadic` to scalar 12-bit `OcpMxFp4`, choosing an optimal `E8M0` scale byte.
pub fn encode_mxfp4_scalar(d: Dyadic, opts: EncodeOpts) -> u64 {
    if d.sig == 0 {
        let sign = if d.neg { 0x08u64 } else { 0u64 };
        return (0x7Fu64 << 4) | sign;
    }
    let sig_bits = 128 - d.sig.leading_zeros();
    let e_msb = d.exp2 + (sig_bits as i32) - 1;
    // Choose E8M0 scale so `|d| / 2^(scale-127)` lands near `[2.0, 4.0)` (exp_field = 2),
    // keeping max dynamic range `[2^-128, 6 * 2^127]`.
    let ideal_scale_exp = (e_msb - 2).clamp(-127, 127);
    let scale_e8m0 = (ideal_scale_exp + 127) as u8;
    let e2m1 = encode_e2m1_with_scale(d, scale_e8m0, opts);
    (u64::from(scale_e8m0) << 4) | u64::from(e2m1)
}

/// Computes `(prev_ulp_bits, next_ulp_bits)` within the active `E8M0` shared scale.
pub fn neighbors_mxfp4_scalar(raw_bits: u64) -> (Option<u64>, Option<u64>) {
    let bits = raw_bits & 0x0FFF;
    let scale = ((bits >> 4) & 0xFF) as u8;
    if scale == 0xFF {
        return (None, None);
    }
    let prefix = u64::from(scale) << 4;
    let e2m1 = (bits & 0x0F) as u8;
    let neg = (e2m1 & 0x08) != 0;
    let mag = e2m1 & 0x07;
    if mag == 0 {
        return (Some(prefix | 0x09), Some(prefix | 0x01));
    }
    if neg {
        let prev = if mag < 7 {
            Some(prefix | 0x08 | u64::from(mag + 1))
        } else {
            None
        };
        let next = if mag == 1 {
            Some(prefix)
        } else {
            Some(prefix | 0x08 | u64::from(mag - 1))
        };
        (prev, next)
    } else {
        let prev = if mag == 1 {
            Some(prefix)
        } else {
            Some(prefix | u64::from(mag - 1))
        };
        let next = if mag < 7 {
            Some(prefix | u64::from(mag + 1))
        } else {
            None
        };
        (prev, next)
    }
}
