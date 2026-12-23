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
    let (elem_cls, elem) = decode_e2m1(e2m1);
    if elem.sig == 0 {
        (elem_cls, Some(Dyadic::zero(elem.neg)))
    } else {
        // Only the minimum shared scale (scale == 0, 2^-127) with subnormal E2M1 (0.5)
        // yields a globally subnormal MXFP4 magnitude (2^-128).
        let cls = if scale == 0 && elem_cls == ValueClass::Subnormal {
            ValueClass::Subnormal
        } else {
            ValueClass::Normal
        };
        (
            cls,
            Some(Dyadic {
                neg: elem.neg,
                sig: elem.sig,
                exp2: elem.exp2.saturating_add(scale_exp),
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
    let unscaled_exp = d.exp2.saturating_sub(scale_exp);
    let sig_bits = 128 - d.sig.leading_zeros();
    let e_msb = unscaled_exp.saturating_add((sig_bits as i32) - 1);

    if e_msb < 0 {
        // Subnormal zone: quantum is 2^-1 (0.5).
        let shift = (-1i32).saturating_sub(unscaled_exp);
        let q = if shift <= 0 {
            d.sig << ((-shift).min(127) as u32)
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
    let target_lsb = e_msb.saturating_sub(1);
    let shift = target_lsb.saturating_sub(unscaled_exp);
    let mut q = if shift <= 0 {
        d.sig << ((-shift).min(127) as u32)
    } else {
        round_shift_right(d.neg, d.sig, shift as u32, opts.round_mode)
    };
    let mut e_unbiased = e_msb;
    if q == 4 {
        q >>= 1;
        e_unbiased = e_unbiased.saturating_add(1);
    }
    let exp_f = e_unbiased.saturating_add(1);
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
    let e_msb = d.exp2.saturating_add((sig_bits as i32) - 1);
    // Choose E8M0 scale so `|d| / 2^(scale-127)` lands near `[2.0, 4.0)` (exp_field = 2),
    // keeping max dynamic range `[2^-128, 6 * 2^127]`.
    let ideal_scale_exp = e_msb.saturating_sub(2).clamp(-127, 127);
    let scale_e8m0 = (ideal_scale_exp + 127) as u8;
    let e2m1 = encode_e2m1_with_scale(d, scale_e8m0, opts);
    (u64::from(scale_e8m0) << 4) | u64::from(e2m1)
}

/// OCP MX v1.0 32-element `MXFP4` block: 1 shared `E8M0` scale byte + 16 packed `E2M1` bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MxFp4Block {
    pub scale_e8m0: u8,
    pub packed_e2m1: [u8; 16],
}

const _: () = assert!(core::mem::size_of::<MxFp4Block>() == 17);

impl MxFp4Block {
    /// Parses a 17-byte `MXFP4` block (`raw[0] = E8M0`, `raw[1..17] = packed E2M1 nibbles`).
    pub fn from_bytes(raw: &[u8; 17]) -> Self {
        let mut packed_e2m1 = [0u8; 16];
        packed_e2m1.copy_from_slice(&raw[1..17]);
        Self {
            scale_e8m0: raw[0],
            packed_e2m1,
        }
    }

    pub fn to_bytes(&self) -> [u8; 17] {
        let mut out = [0u8; 17];
        out[0] = self.scale_e8m0;
        out[1..17].copy_from_slice(&self.packed_e2m1);
        out
    }

    /// Dequantizes all 32 elements; `scale_e8m0 == 0xFF` yields `f64::NAN` for all 32 elements.
    pub fn dequantize_f64(&self, out: &mut [f64; 32]) {
        if self.scale_e8m0 == 0xFF {
            out.fill(f64::NAN);
            return;
        }
        let prefix = u64::from(self.scale_e8m0) << 4;
        for i in 0..16 {
            let b = self.packed_e2m1[i];
            let (_, d0) = decode_mxfp4_scalar(prefix | u64::from(b & 0x0F));
            let (_, d1) = decode_mxfp4_scalar(prefix | u64::from(b >> 4));
            out[2 * i] = d0.map_or(f64::NAN, Dyadic::to_f64);
            out[2 * i + 1] = d1.map_or(f64::NAN, Dyadic::to_f64);
        }
    }

    /// Quantizes 32 `f64` values per OCP MX v1.0 §6.3 shared `E8M0` scale selection.
    pub fn quantize_f64(values: &[f64; 32], opts: EncodeOpts) -> Self {
        let mut max_exp: Option<i32> = None;
        for &v in values {
            let Some(d) = Dyadic::from_f64(v) else {
                if v.is_nan() || !opts.saturate {
                    return Self {
                        scale_e8m0: 0xFF,
                        packed_e2m1: [0u8; 16],
                    };
                }
                max_exp = Some(129);
                continue;
            };
            if d.sig != 0 {
                let sig_bits = 128 - d.sig.leading_zeros();
                let e_msb = d.exp2 + (sig_bits as i32) - 1;
                max_exp = Some(match max_exp {
                    Some(cur) if cur >= e_msb => cur,
                    _ => e_msb,
                });
            }
        }
        let scale_e8m0 = match max_exp {
            None => 127u8,
            Some(e_max) => ((e_max - 2).clamp(-127, 127) + 127) as u8,
        };
        let mut packed = [0u8; 16];
        for i in 0..16 {
            let n0 = match Dyadic::from_f64(values[2 * i]) {
                Some(d) => encode_e2m1_with_scale(d, scale_e8m0, opts),
                None => {
                    if values[2 * i].is_sign_negative() {
                        0x0F
                    } else {
                        0x07
                    }
                }
            };
            let n1 = match Dyadic::from_f64(values[2 * i + 1]) {
                Some(d) => encode_e2m1_with_scale(d, scale_e8m0, opts),
                None => {
                    if values[2 * i + 1].is_sign_negative() {
                        0x0F
                    } else {
                        0x07
                    }
                }
            };
            packed[i] = (n0 & 0x0F) | ((n1 & 0x0F) << 4);
        }
        Self {
            scale_e8m0,
            packed_e2m1: packed,
        }
    }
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
