#![no_std]
#![forbid(unsafe_code)]

//! `#![no_std]` bit-level floating-point and AI block-quantization codec.

pub mod fp8_mxfp4;
pub mod gguf_q4k;
pub mod ieee;
pub mod posit16;
pub mod rational;
pub mod swamping;

pub use fp8_mxfp4::MxFp4Block;
pub use gguf_q4k::BlockQ4K;
pub use posit16::{posit16_layout, Posit16Layout};
pub use rational::{Dyadic, EncodeOpts, ExactDecimal, RoundMode};

/// Supported scalar floating-point and microscaling formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarFormat {
    Fp64,
    Fp32,
    Fp16,
    Bf16,
    OcpE4M3,
    OcpE5M2,
    OcpMxFp4,
    Posit16Es1,
}

impl ScalarFormat {
    /// Total bit width of `raw_bits` for this format (`OcpMxFp4` = 8-bit E8M0 + 4-bit E2M1).
    pub const fn bit_width(self) -> u8 {
        match self {
            Self::Fp64 => 64,
            Self::Fp32 => 32,
            Self::Fp16 | Self::Bf16 | Self::Posit16Es1 => 16,
            Self::OcpE4M3 | Self::OcpE5M2 => 8,
            Self::OcpMxFp4 => 12,
        }
    }

    /// Mask of active low bits for this format.
    pub const fn bit_mask(self) -> u64 {
        let w = self.bit_width();
        if w == 64 {
            u64::MAX
        } else {
            (1u64 << w) - 1
        }
    }
}

/// Classification of a decoded scalar bit pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueClass {
    Zero { neg: bool },
    Subnormal,
    Normal,
    Infinity { neg: bool },
    NaN { quiet: bool, payload: u64 },
    NaR,
}

/// Full decoded scalar view with exact dyadic decimal and ULP neighbors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DecodedScalar {
    pub raw_bits: u64,
    pub category: ValueClass,
    pub exact_decimal: ExactDecimal,
    pub prev_ulp_bits: Option<u64>,
    pub next_ulp_bits: Option<u64>,
    pub ulp_distance_f64: f64,
}

/// Decodes raw bits into `(ValueClass, Option<Dyadic>)`.
pub fn decode_scalar_dyadic(fmt: ScalarFormat, raw_bits: u64) -> (ValueClass, Option<Dyadic>) {
    match fmt {
        ScalarFormat::Fp64 => ieee::decode_ieee(ieee::FP64_SPEC, raw_bits),
        ScalarFormat::Fp32 => ieee::decode_ieee(ieee::FP32_SPEC, raw_bits),
        ScalarFormat::Fp16 => ieee::decode_ieee(ieee::FP16_SPEC, raw_bits),
        ScalarFormat::Bf16 => ieee::decode_ieee(ieee::BF16_SPEC, raw_bits),
        ScalarFormat::OcpE4M3 => fp8_mxfp4::decode_e4m3(raw_bits),
        ScalarFormat::OcpE5M2 => fp8_mxfp4::decode_e5m2(raw_bits),
        ScalarFormat::OcpMxFp4 => fp8_mxfp4::decode_mxfp4_scalar(raw_bits),
        ScalarFormat::Posit16Es1 => posit16::decode_posit16(raw_bits),
    }
}

/// Decodes raw bits into a full `DecodedScalar` with exact decimal and ULP spacing.
pub fn decode_scalar(fmt: ScalarFormat, raw_bits: u64) -> DecodedScalar {
    let masked = raw_bits & fmt.bit_mask();
    let (category, dyadic) = decode_scalar_dyadic(fmt, masked);
    let exact_decimal = match (category, dyadic) {
        (_, Some(d)) => ExactDecimal::from_dyadic(d),
        (ValueClass::Infinity { neg: false }, None) => ExactDecimal::from_ascii("+Infinity"),
        (ValueClass::Infinity { neg: true }, None) => ExactDecimal::from_ascii("-Infinity"),
        (ValueClass::NaN { .. }, None) => ExactDecimal::from_ascii("NaN"),
        (ValueClass::NaR, None) => ExactDecimal::from_ascii("NaR"),
        (_, None) => ExactDecimal::from_ascii("NaN"),
    };
    let (prev_ulp_bits, next_ulp_bits) = match fmt {
        ScalarFormat::Fp64 => ieee::neighbors_ieee(ieee::FP64_SPEC, masked),
        ScalarFormat::Fp32 => ieee::neighbors_ieee(ieee::FP32_SPEC, masked),
        ScalarFormat::Fp16 => ieee::neighbors_ieee(ieee::FP16_SPEC, masked),
        ScalarFormat::Bf16 => ieee::neighbors_ieee(ieee::BF16_SPEC, masked),
        ScalarFormat::OcpE4M3 => fp8_mxfp4::neighbors_e4m3(masked),
        ScalarFormat::OcpE5M2 => fp8_mxfp4::neighbors_e5m2(masked),
        ScalarFormat::OcpMxFp4 => fp8_mxfp4::neighbors_mxfp4_scalar(masked),
        ScalarFormat::Posit16Es1 => posit16::neighbors_posit16(masked),
    };
    let ulp_distance_f64 = match dyadic {
        None => f64::NAN,
        Some(cur) => {
            let cur_f = cur.to_f64();
            if cur.neg {
                if let Some(p) = prev_ulp_bits {
                    let (_, pd) = decode_scalar_dyadic(fmt, p);
                    cur_f - pd.map_or(f64::NAN, Dyadic::to_f64)
                } else if let Some(n) = next_ulp_bits {
                    let (_, nd) = decode_scalar_dyadic(fmt, n);
                    nd.map_or(f64::NAN, Dyadic::to_f64) - cur_f
                } else {
                    f64::NAN
                }
            } else if let Some(n) = next_ulp_bits {
                let (_, nd) = decode_scalar_dyadic(fmt, n);
                nd.map_or(f64::NAN, Dyadic::to_f64) - cur_f
            } else if let Some(p) = prev_ulp_bits {
                let (_, pd) = decode_scalar_dyadic(fmt, p);
                cur_f - pd.map_or(f64::NAN, Dyadic::to_f64)
            } else {
                f64::NAN
            }
        }
    };
    DecodedScalar {
        raw_bits: masked,
        category,
        exact_decimal,
        prev_ulp_bits,
        next_ulp_bits,
        ulp_distance_f64,
    }
}

/// Encodes an exact finite `Dyadic` rational into `fmt` under `opts`.
pub fn encode_scalar_dyadic(fmt: ScalarFormat, d: Dyadic, opts: EncodeOpts) -> u64 {
    match fmt {
        ScalarFormat::Fp64 => ieee::encode_ieee(ieee::FP64_SPEC, d, opts),
        ScalarFormat::Fp32 => ieee::encode_ieee(ieee::FP32_SPEC, d, opts),
        ScalarFormat::Fp16 => ieee::encode_ieee(ieee::FP16_SPEC, d, opts),
        ScalarFormat::Bf16 => ieee::encode_ieee(ieee::BF16_SPEC, d, opts),
        ScalarFormat::OcpE4M3 => fp8_mxfp4::encode_e4m3(d, opts),
        ScalarFormat::OcpE5M2 => fp8_mxfp4::encode_e5m2(d, opts),
        ScalarFormat::OcpMxFp4 => fp8_mxfp4::encode_mxfp4_scalar(d, opts),
        ScalarFormat::Posit16Es1 => posit16::encode_posit16(d, opts),
    }
}

/// Encodes an `f64` (including Inf/NaN) into `fmt` under `opts`.
pub fn encode_scalar_f64(fmt: ScalarFormat, v: f64, opts: EncodeOpts) -> u64 {
    if let Some(d) = Dyadic::from_f64(v) {
        return encode_scalar_dyadic(fmt, d, opts);
    }
    let neg = v.is_sign_negative();
    let is_inf = v.is_infinite();
    match fmt {
        ScalarFormat::Fp64 => {
            if is_inf {
                ieee::FP64_SPEC.infinity(neg)
            } else {
                ieee::FP64_SPEC.canonical_nan(false)
            }
        }
        ScalarFormat::Fp32 => {
            if is_inf {
                ieee::FP32_SPEC.infinity(neg)
            } else {
                ieee::FP32_SPEC.canonical_nan(false)
            }
        }
        ScalarFormat::Fp16 => {
            if is_inf {
                ieee::FP16_SPEC.infinity(neg)
            } else {
                ieee::FP16_SPEC.canonical_nan(false)
            }
        }
        ScalarFormat::Bf16 => {
            if is_inf {
                ieee::BF16_SPEC.infinity(neg)
            } else {
                ieee::BF16_SPEC.canonical_nan(false)
            }
        }
        ScalarFormat::OcpE4M3 => {
            if is_inf && opts.saturate {
                let sign = if neg {
                    fp8_mxfp4::OCP_E4M3_SPEC.sign_bit()
                } else {
                    0
                };
                sign | fp8_mxfp4::OCP_E4M3_SPEC.max_finite_mag()
            } else {
                fp8_mxfp4::OCP_E4M3_SPEC.canonical_nan(neg && is_inf)
            }
        }
        ScalarFormat::OcpE5M2 => {
            if is_inf && opts.saturate {
                let sign = if neg {
                    fp8_mxfp4::OCP_E5M2_SPEC.sign_bit()
                } else {
                    0
                };
                sign | fp8_mxfp4::OCP_E5M2_SPEC.max_finite_mag()
            } else if is_inf {
                fp8_mxfp4::OCP_E5M2_SPEC.infinity(neg)
            } else {
                fp8_mxfp4::OCP_E5M2_SPEC.canonical_nan(false)
            }
        }
        ScalarFormat::OcpMxFp4 => {
            if is_inf && opts.saturate {
                let sign = if neg { 0x08u64 } else { 0u64 };
                (0xFEu64 << 4) | sign | 0x07
            } else {
                0xFF0 // E8M0 = 0xFF => NaN
            }
        }
        ScalarFormat::Posit16Es1 => 0x8000, // NaR
    }
}
