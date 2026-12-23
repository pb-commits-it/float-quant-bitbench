use crate::rational::{round_shift_right, Dyadic, EncodeOpts, RoundMode};
use crate::ValueClass;

/// Binary floating-point parameter table shared by IEEE 754 and OCP FP8 formats.
#[derive(Clone, Copy, Debug)]
pub struct IeeeSpec {
    pub exp_bits: u32,
    pub mant_bits: u32,
    pub bias: i32,
    pub has_inf: bool,
    pub max_finite_exp: i32,
    pub max_finite_mant: u64,
}

pub const FP64_SPEC: IeeeSpec = IeeeSpec {
    exp_bits: 11,
    mant_bits: 52,
    bias: 1023,
    has_inf: true,
    max_finite_exp: 2046,
    max_finite_mant: (1u64 << 52) - 1,
};

pub const FP32_SPEC: IeeeSpec = IeeeSpec {
    exp_bits: 8,
    mant_bits: 23,
    bias: 127,
    has_inf: true,
    max_finite_exp: 254,
    max_finite_mant: (1u64 << 23) - 1,
};

pub const FP16_SPEC: IeeeSpec = IeeeSpec {
    exp_bits: 5,
    mant_bits: 10,
    bias: 15,
    has_inf: true,
    max_finite_exp: 30,
    max_finite_mant: (1u64 << 10) - 1,
};

pub const BF16_SPEC: IeeeSpec = IeeeSpec {
    exp_bits: 8,
    mant_bits: 7,
    bias: 127,
    has_inf: true,
    max_finite_exp: 254,
    max_finite_mant: (1u64 << 7) - 1,
};

impl IeeeSpec {
    pub const fn total_bits(self) -> u32 {
        1 + self.exp_bits + self.mant_bits
    }

    pub const fn width_mask(self) -> u64 {
        let bits = self.total_bits();
        if bits == 64 {
            u64::MAX
        } else {
            (1u64 << bits) - 1
        }
    }

    pub const fn sign_bit(self) -> u64 {
        1u64 << (self.exp_bits + self.mant_bits)
    }

    pub const fn max_finite_mag(self) -> u64 {
        ((self.max_finite_exp as u64) << self.mant_bits) | self.max_finite_mant
    }

    pub const fn canonical_nan(self, neg: bool) -> u64 {
        let sign = if neg { self.sign_bit() } else { 0 };
        let exp_all = ((1u64 << self.exp_bits) - 1) << self.mant_bits;
        if self.has_inf {
            sign | exp_all | (1u64 << (self.mant_bits - 1))
        } else {
            // OCP E4M3: only S.1111.111 is NaN.
            sign | exp_all | ((1u64 << self.mant_bits) - 1)
        }
    }

    pub const fn infinity(self, neg: bool) -> u64 {
        let sign = if neg { self.sign_bit() } else { 0 };
        let exp_all = ((1u64 << self.exp_bits) - 1) << self.mant_bits;
        sign | exp_all
    }
}

/// Decodes raw bits under `spec` into `(ValueClass, Option<Dyadic>)`.
pub fn decode_ieee(spec: IeeeSpec, raw_bits: u64) -> (ValueClass, Option<Dyadic>) {
    let bits = raw_bits & spec.width_mask();
    let neg = (bits & spec.sign_bit()) != 0;
    let exp_mask = (1u64 << spec.exp_bits) - 1;
    let mant_mask = (1u64 << spec.mant_bits) - 1;
    let exp = ((bits >> spec.mant_bits) & exp_mask) as i32;
    let frac = bits & mant_mask;

    if exp == 0 {
        if frac == 0 {
            (ValueClass::Zero { neg }, Some(Dyadic::zero(neg)))
        } else {
            (
                ValueClass::Subnormal,
                Some(Dyadic {
                    neg,
                    sig: u128::from(frac),
                    exp2: 1 - spec.bias - (spec.mant_bits as i32),
                }),
            )
        }
    } else if exp == (exp_mask as i32) {
        if !spec.has_inf {
            if frac == mant_mask {
                (
                    ValueClass::NaN {
                        quiet: true,
                        payload: 0,
                    },
                    None,
                )
            } else {
                let sig = u128::from((1u64 << spec.mant_bits) | frac);
                (
                    ValueClass::Normal,
                    Some(Dyadic {
                        neg,
                        sig,
                        exp2: exp - spec.bias - (spec.mant_bits as i32),
                    }),
                )
            }
        } else if frac == 0 {
            (ValueClass::Infinity { neg }, None)
        } else {
            let qbit = 1u64 << (spec.mant_bits - 1);
            (
                ValueClass::NaN {
                    quiet: (frac & qbit) != 0,
                    payload: frac & (qbit - 1),
                },
                None,
            )
        }
    } else {
        let sig = u128::from((1u64 << spec.mant_bits) | frac);
        (
            ValueClass::Normal,
            Some(Dyadic {
                neg,
                sig,
                exp2: exp - spec.bias - (spec.mant_bits as i32),
            }),
        )
    }
}

/// Encodes an exact finite `Dyadic` under `spec` and `EncodeOpts`.
pub fn encode_ieee(spec: IeeeSpec, d: Dyadic, opts: EncodeOpts) -> u64 {
    let sign = if d.neg { spec.sign_bit() } else { 0 };
    if d.sig == 0 {
        return sign;
    }
    let sig_bits = 128 - d.sig.leading_zeros();
    let e_msb = d.exp2.saturating_add((sig_bits as i32) - 1);
    let min_norm_e = 1 - spec.bias;

    let (exp_field, mant_field) = if e_msb < min_norm_e {
        let target_lsb = min_norm_e - (spec.mant_bits as i32);
        let shift = target_lsb.saturating_sub(d.exp2);
        let q = if shift <= 0 {
            d.sig << ((-shift) as u32)
        } else {
            round_shift_right(d.neg, d.sig, shift as u32, opts.round_mode)
        };
        let norm_thresh = 1u128 << spec.mant_bits;
        if q == 0 {
            return sign;
        } else if q < norm_thresh {
            if opts.ftz {
                return sign;
            }
            (0i32, q as u64)
        } else {
            (1i32, 0u64)
        }
    } else {
        let target_lsb = e_msb.saturating_sub(spec.mant_bits as i32);
        let shift = target_lsb.saturating_sub(d.exp2);
        let mut q = if shift <= 0 {
            d.sig << ((-shift).min(127) as u32)
        } else {
            round_shift_right(d.neg, d.sig, shift as u32, opts.round_mode)
        };
        let mut e_unbiased = e_msb;
        if q == (1u128 << (spec.mant_bits + 1)) {
            q >>= 1;
            e_unbiased = e_unbiased.saturating_add(1);
        }
        let exp_f = e_unbiased.saturating_add(spec.bias);
        let mant_f = (q as u64) & ((1u64 << spec.mant_bits) - 1);
        let overflow = exp_f > spec.max_finite_exp
            || (exp_f == spec.max_finite_exp && mant_f > spec.max_finite_mant);
        if overflow {
            return encode_overflow(spec, d.neg, opts);
        }
        (exp_f, mant_f)
    };
    sign | ((exp_field as u64) << spec.mant_bits) | mant_field
}

fn encode_overflow(spec: IeeeSpec, neg: bool, opts: EncodeOpts) -> u64 {
    let sign = if neg { spec.sign_bit() } else { 0 };
    let max_fin = sign | spec.max_finite_mag();
    if opts.saturate {
        return max_fin;
    }
    let clamp = match opts.round_mode {
        RoundMode::TowardZero => true,
        RoundMode::TowardPosInf => neg,
        RoundMode::TowardNegInf => !neg,
        RoundMode::TiesToEven | RoundMode::TiesAwayFromZero => false,
    };
    if clamp {
        max_fin
    } else if spec.has_inf {
        spec.infinity(neg)
    } else {
        spec.canonical_nan(neg)
    }
}

/// Computes strictly ordered `(prev_ulp_bits, next_ulp_bits)` for finite IEEE/FP8 values.
pub fn neighbors_ieee(spec: IeeeSpec, raw_bits: u64) -> (Option<u64>, Option<u64>) {
    let bits = raw_bits & spec.width_mask();
    let (cls, _) = decode_ieee(spec, bits);
    match cls {
        ValueClass::Infinity { .. } | ValueClass::NaN { .. } | ValueClass::NaR => (None, None),
        ValueClass::Zero { .. } => (Some(spec.sign_bit() | 1), Some(1)),
        ValueClass::Subnormal | ValueClass::Normal => {
            let neg = (bits & spec.sign_bit()) != 0;
            let mag = bits & !spec.sign_bit();
            let max_mag = spec.max_finite_mag();
            if neg {
                let prev = if mag < max_mag {
                    Some(spec.sign_bit() | (mag + 1))
                } else {
                    None
                };
                let next = if mag == 1 {
                    Some(0)
                } else {
                    Some(spec.sign_bit() | (mag - 1))
                };
                (prev, next)
            } else {
                let prev = if mag == 1 { Some(0) } else { Some(mag - 1) };
                let next = if mag < max_mag { Some(mag + 1) } else { None };
                (prev, next)
            }
        }
    }
}
