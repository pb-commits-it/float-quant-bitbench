use core::cmp::Ordering;

use crate::rational::{should_round_up, Dyadic, EncodeOpts, RoundMode};
use crate::ValueClass;

/// Decoded variable-length field layout of a 16-bit `Posit16 (es=1)` word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Posit16Layout {
    pub regime_bits: u8,
    pub exp_bits: u8,
    pub frac_bits: u8,
    pub regime_k: i8,
}

/// Inspects the variable-length regime/exponent/fraction bit counts of a `Posit16Es1` word.
pub fn posit16_layout(raw_bits: u16) -> Posit16Layout {
    if raw_bits == 0x0000 || raw_bits == 0x8000 {
        return Posit16Layout {
            regime_bits: 0,
            exp_bits: 0,
            frac_bits: 0,
            regime_k: 0,
        };
    }
    let neg = (raw_bits & 0x8000) != 0;
    let mag = if neg {
        raw_bits.wrapping_neg()
    } else {
        raw_bits
    };
    let r_bit = (mag >> 14) & 1;
    let rem = mag << 1;
    let m = if r_bit == 1 {
        (!rem).leading_zeros()
    } else {
        rem.leading_zeros()
    };
    let k: i32 = if r_bit == 1 {
        (m as i32) - 1
    } else {
        -(m as i32)
    };
    let reg_bits = (m + 1).min(15);
    let rem_bits = 15 - reg_bits;
    let exp_bits = if rem_bits >= 1 { 1 } else { 0 };
    let frac_bits = rem_bits.saturating_sub(1);
    Posit16Layout {
        regime_bits: reg_bits as u8,
        exp_bits: exp_bits as u8,
        frac_bits: frac_bits as u8,
        regime_k: k as i8,
    }
}

/// Decodes a `Posit16 (es = 1, useed = 4)` word per Posit Standard 2022.
pub fn decode_posit16(raw_bits: u64) -> (ValueClass, Option<Dyadic>) {
    let bits = (raw_bits & 0xFFFF) as u16;
    if bits == 0x0000 {
        return (ValueClass::Zero { neg: false }, Some(Dyadic::zero(false)));
    }
    if bits == 0x8000 {
        return (ValueClass::NaR, None);
    }
    let neg = (bits & 0x8000) != 0;
    let mag = if neg { bits.wrapping_neg() } else { bits };
    let layout = posit16_layout(bits);
    let rem_bits = u32::from(layout.exp_bits) + u32::from(layout.frac_bits);
    let exp_bit = if layout.exp_bits == 1 {
        i32::from((mag >> (rem_bits - 1)) & 1)
    } else {
        0
    };
    let frac_bits = u32::from(layout.frac_bits);
    let frac = if frac_bits > 0 {
        mag & ((1u16 << frac_bits) - 1)
    } else {
        0
    };
    let sig = u128::from((1u64 << frac_bits) | u64::from(frac));
    let exp2 = 2 * i32::from(layout.regime_k) + exp_bit - (frac_bits as i32);
    (ValueClass::Normal, Some(Dyadic { neg, sig, exp2 }))
}

/// Encodes a finite `Dyadic` to `Posit16 (es = 1)` per Posit Standard 2022 §3.3.
pub fn encode_posit16(d: Dyadic, opts: EncodeOpts) -> u64 {
    if d.sig == 0 {
        return 0x0000;
    }
    let sig_bits = 128 - d.sig.leading_zeros();
    let e_msb = d.exp2 + (sig_bits as i32) - 1;

    // Clamping outside `[minpos = 2^-28, maxpos = 2^28]`.
    if e_msb >= 28 {
        let mag = 0x7FFFu16;
        let out = if d.neg { mag.wrapping_neg() } else { mag };
        return u64::from(out);
    }
    if e_msb < -28 {
        let use_minpos = match opts.round_mode {
            RoundMode::TiesToEven | RoundMode::TiesAwayFromZero => true,
            RoundMode::TowardZero => opts.saturate,
            RoundMode::TowardPosInf => !d.neg,
            RoundMode::TowardNegInf => d.neg,
        };
        if !use_minpos {
            return 0x0000;
        }
        let mag = 0x0001u16;
        let out = if d.neg { mag.wrapping_neg() } else { mag };
        return u64::from(out);
    }

    let k = e_msb.div_euclid(2);
    let exp_bit = e_msb.rem_euclid(2) as u16;
    let (reg_bits, prefix): (u32, u16) = if k >= 0 {
        let m = (k + 1) as u32;
        (m + 1, ((1u16 << m) - 1) << 1)
    } else {
        let m = (-k) as u32;
        (m + 1, 1u16)
    };
    let rem_bits = 15 - reg_bits;

    let mag = if rem_bits == 0 {
        // Exact geometric-mean boundary (`k = 13` at `2^26..2^28` or `k = -14` at `2^-28..2^-26`).
        let base = prefix;
        let guard = exp_bit == 1;
        let sticky = d.sig != (1u128 << (sig_bits - 1));
        let inc = should_round_up(d.neg, (base & 1) != 0, guard, sticky, opts.round_mode);
        base + u16::from(inc)
    } else {
        let frac_bits = rem_bits - 1;
        let target_lsb = e_msb - (frac_bits as i32);
        let shift = target_lsb - d.exp2;
        let (frac_unrounded, guard, sticky) = if shift <= 0 {
            let q = d.sig << ((-shift) as u32);
            ((q as u16) & ((1u16 << frac_bits) - 1), false, false)
        } else {
            let s = shift as u32;
            let (q, g, st) = match s.cmp(&128) {
                Ordering::Less => {
                    let q = d.sig >> s;
                    let half = 1u128 << (s - 1);
                    let rem = d.sig & ((1u128 << s) - 1);
                    (q, rem >= half, (rem & (half - 1)) != 0)
                }
                Ordering::Equal => {
                    let half = 1u128 << 127;
                    (0, d.sig >= half, (d.sig & (half - 1)) != 0)
                }
                Ordering::Greater => (0, false, true),
            };
            let mask = if frac_bits == 0 {
                0
            } else {
                (1u16 << frac_bits) - 1
            };
            ((q as u16) & mask, g, st)
        };
        let base = (prefix << rem_bits) | (exp_bit << frac_bits) | frac_unrounded;
        let inc = should_round_up(d.neg, (base & 1) != 0, guard, sticky, opts.round_mode);
        base + u16::from(inc)
    };

    let out = if d.neg { mag.wrapping_neg() } else { mag };
    u64::from(out)
}

/// Computes strictly ordered `(prev_ulp_bits, next_ulp_bits)` using exact `i16` posit ordering.
pub fn neighbors_posit16(raw_bits: u64) -> (Option<u64>, Option<u64>) {
    let bits = (raw_bits & 0xFFFF) as u16;
    if bits == 0x8000 {
        return (None, None);
    }
    let s = bits as i16;
    let prev = if s > i16::MIN + 1 {
        Some(u64::from((s - 1) as u16))
    } else {
        None
    };
    let next = if s < i16::MAX {
        Some(u64::from((s + 1) as u16))
    } else {
        None
    };
    (prev, next)
}
