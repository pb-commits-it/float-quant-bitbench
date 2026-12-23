use crate::ieee::{decode_ieee, encode_ieee, FP16_SPEC, FP32_SPEC};
use crate::rational::{Dyadic, EncodeOpts, RoundMode};

/// Exact 144-byte GGUF `block_q4_K` super-block layout for 256 weights (`4.50` bpw).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockQ4K {
    pub d: u16,
    pub dmin: u16,
    pub scales: [u8; 12],
    pub qs: [u8; 128],
}

const _: () = assert!(core::mem::size_of::<BlockQ4K>() == 144);

/// Per-super-block and per-sub-block quantization error metrics for `BlockQ4K`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Q4KErrorSummary {
    pub rmse: f64,
    pub max_abs_err: f64,
    pub subblock_rmse: [f64; 8],
    pub subblock_max_err: [f64; 8],
    pub d_f32: f32,
    pub dmin_f32: f32,
}

/// Unpacks 6-bit `(scale, min)` for sub-block `j` (`0..8`) per `llama.cpp` `get_scale_min_k4`.
pub const fn get_scale_min_k4(j: usize, scales: &[u8; 12]) -> (u8, u8) {
    if j >= 8 {
        return (0, 0);
    }
    if j < 4 {
        (scales[j] & 63, scales[j + 4] & 63)
    } else {
        let sc = (scales[j + 4] & 0x0F) | ((scales[j - 4] >> 6) << 4);
        let m = (scales[j + 4] >> 4) | ((scales[j] >> 6) << 4);
        (sc, m)
    }
}

/// Packs 8 6-bit scales and 8 6-bit mins into the 12-byte `BlockQ4K::scales` field.
pub const fn pack_scales_mins_k4(sc: &[u8; 8], mins: &[u8; 8]) -> [u8; 12] {
    let mut out = [0u8; 12];
    let mut j = 0usize;
    while j < 4 {
        out[j] = (sc[j] & 0x3F) | ((sc[j + 4] & 0x30) << 2);
        out[j + 4] = (mins[j] & 0x3F) | ((mins[j + 4] & 0x30) << 2);
        out[j + 8] = (sc[j + 4] & 0x0F) | ((mins[j + 4] & 0x0F) << 4);
        j += 1;
    }
    out
}

fn fp16_to_f32(bits: u16) -> f32 {
    let (cls, dyadic) = decode_ieee(FP16_SPEC, u64::from(bits));
    match (cls, dyadic) {
        (_, Some(d)) => {
            let f32_bits = encode_ieee(FP32_SPEC, d, EncodeOpts::new(RoundMode::TiesToEven)) as u32;
            f32::from_bits(f32_bits)
        }
        (crate::ValueClass::Infinity { neg: false }, None) => f32::INFINITY,
        (crate::ValueClass::Infinity { neg: true }, None) => f32::NEG_INFINITY,
        _ => f32::NAN,
    }
}

fn f64_to_fp16_sat(v: f64) -> u16 {
    if v.is_nan() {
        return 0;
    }
    if v.is_infinite() {
        // Saturate infinite super-block scales to +/-65504.0 (0x7BFF / 0xFBFF)
        return if v.is_sign_negative() { 0xFBFF } else { 0x7BFF };
    }
    let Some(d) = Dyadic::from_f64(v) else {
        return 0;
    };
    encode_ieee(
        FP16_SPEC,
        d,
        EncodeOpts {
            round_mode: RoundMode::TiesToEven,
            ftz: false,
            saturate: true,
        },
    ) as u16
}

fn round_clamp_u8_f64(v: f64, max_val: u8) -> u8 {
    if v.is_nan() || v <= 0.0 {
        0
    } else if v >= f64::from(max_val) {
        max_val
    } else {
        (v + 0.5) as u8
    }
}

fn abs_f64(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & 0x7FFF_FFFF_FFFF_FFFF)
}

fn sqrt_f64(x: f64) -> f64 {
    if !x.is_finite() || x <= 0.0 {
        return 0.0;
    }
    let mut g = f64::from_bits((x.to_bits() >> 1) + (0x3FF0_0000_0000_0000u64 >> 1));
    let mut i = 0;
    while i < 8 {
        g = 0.5 * (g + x / g);
        i += 1;
    }
    g
}

impl BlockQ4K {
    /// Parses a 144-byte little-endian GGUF `block_q4_K` buffer without `unsafe`.
    pub fn from_bytes(raw: &[u8; 144]) -> Self {
        let d = u16::from_le_bytes([raw[0], raw[1]]);
        let dmin = u16::from_le_bytes([raw[2], raw[3]]);
        let mut scales = [0u8; 12];
        scales.copy_from_slice(&raw[4..16]);
        let mut qs = [0u8; 128];
        qs.copy_from_slice(&raw[16..144]);
        Self {
            d,
            dmin,
            scales,
            qs,
        }
    }

    /// Serializes this `BlockQ4K` into its exact 144-byte little-endian GGUF representation.
    pub fn to_bytes(&self) -> [u8; 144] {
        let mut out = [0u8; 144];
        out[0..2].copy_from_slice(&self.d.to_le_bytes());
        out[2..4].copy_from_slice(&self.dmin.to_le_bytes());
        out[4..16].copy_from_slice(&self.scales);
        out[16..144].copy_from_slice(&self.qs);
        out
    }

    /// Dequantizes all 256 weights using `llama.cpp` formula `w = d * sc * q - dmin * m`.
    pub fn dequantize_f32(&self, out: &mut [f32; 256]) {
        let d = fp16_to_f32(self.d);
        let dmin = fp16_to_f32(self.dmin);
        for g in 0..4 {
            let is = 2 * g;
            let q_off = 32 * g;
            let w_off = 64 * g;
            let (sc1, m1) = get_scale_min_k4(is, &self.scales);
            let (sc2, m2) = get_scale_min_k4(is + 1, &self.scales);
            let d1 = d * f32::from(sc1);
            let min1 = dmin * f32::from(m1);
            let d2 = d * f32::from(sc2);
            let min2 = dmin * f32::from(m2);
            for l in 0..32 {
                let b = self.qs[q_off + l];
                out[w_off + l] = d1 * f32::from(b & 0x0F) - min1;
                out[w_off + 32 + l] = d2 * f32::from(b >> 4) - min2;
            }
        }
    }

    /// Quantizes 256 `f32` weights into a 144-byte GGUF `BlockQ4K` super-block.
    /// Computes ranges in `f64` and saturates FP16 scales so extreme `f32` spans stay finite.
    pub fn quantize_f32(weights: &[f32; 256]) -> Self {
        let mut raw_sc = [0.0f64; 8];
        let mut raw_min = [0.0f64; 8];
        let mut max_sc = 0.0f64;
        let mut max_min = 0.0f64;
        for sb in 0..8 {
            let base = sb * 32;
            let mut min_v = 0.0f64;
            let mut max_v = 0.0f64;
            for l in 0..32 {
                let w = weights[base + l];
                if !w.is_finite() {
                    continue;
                }
                let wf = f64::from(w);
                if wf < min_v {
                    min_v = wf;
                }
                if wf > max_v {
                    max_v = wf;
                }
            }
            let sc = (max_v - min_v) / 15.0;
            let mn = -min_v;
            raw_sc[sb] = sc;
            raw_min[sb] = mn;
            if sc > max_sc {
                max_sc = sc;
            }
            if mn > max_min {
                max_min = mn;
            }
        }
        let d_bits = f64_to_fp16_sat(max_sc / 63.0);
        let dmin_bits = f64_to_fp16_sat(max_min / 63.0);
        let d_f = f64::from(fp16_to_f32(d_bits));
        let dmin_f = f64::from(fp16_to_f32(dmin_bits));

        let mut sc_q = [0u8; 8];
        let mut m_q = [0u8; 8];
        for sb in 0..8 {
            sc_q[sb] = if d_f > 0.0 {
                round_clamp_u8_f64(raw_sc[sb] / d_f, 63)
            } else {
                0
            };
            m_q[sb] = if dmin_f > 0.0 {
                round_clamp_u8_f64(raw_min[sb] / dmin_f, 63)
            } else {
                0
            };
        }
        let scales = pack_scales_mins_k4(&sc_q, &m_q);
        let mut qs = [0u8; 128];
        for g in 0..4 {
            let is = 2 * g;
            let q_off = 32 * g;
            let w_off = 64 * g;
            let d1 = d_f * f64::from(sc_q[is]);
            let min1 = dmin_f * f64::from(m_q[is]);
            let d2 = d_f * f64::from(sc_q[is + 1]);
            let min2 = dmin_f * f64::from(m_q[is + 1]);
            for l in 0..32 {
                let w1 = f64::from(weights[w_off + l]);
                let w2 = f64::from(weights[w_off + 32 + l]);
                let q1 = if w1.is_nan() {
                    0
                } else if d1 > 0.0 {
                    round_clamp_u8_f64((w1 + min1) / d1, 15)
                } else if w1.is_infinite() && !w1.is_sign_negative() {
                    15
                } else {
                    0
                };
                let q2 = if w2.is_nan() {
                    0
                } else if d2 > 0.0 {
                    round_clamp_u8_f64((w2 + min2) / d2, 15)
                } else if w2.is_infinite() && !w2.is_sign_negative() {
                    15
                } else {
                    0
                };
                qs[q_off + l] = (q1 & 0x0F) | ((q2 & 0x0F) << 4);
            }
        }
        Self {
            d: d_bits,
            dmin: dmin_bits,
            scales,
            qs,
        }
    }
}

/// Computes super-block and per-sub-block RMSE and max absolute error.
pub fn evaluate_q4k_error(orig: &[f32; 256], blk: &BlockQ4K) -> Q4KErrorSummary {
    let mut dq = [0.0f32; 256];
    blk.dequantize_f32(&mut dq);
    let mut total_sq = 0.0f64;
    let mut total_max = 0.0f64;
    let mut sb_rmse = [0.0f64; 8];
    let mut sb_max = [0.0f64; 8];
    for sb in 0..8 {
        let mut sq = 0.0f64;
        let mut mx = 0.0f64;
        for l in 0..32 {
            let idx = sb * 32 + l;
            let err = abs_f64(f64::from(orig[idx]) - f64::from(dq[idx]));
            sq += err * err;
            if err > mx {
                mx = err;
            }
        }
        sb_rmse[sb] = sqrt_f64(sq / 32.0);
        sb_max[sb] = mx;
        total_sq += sq;
        if mx > total_max {
            total_max = mx;
        }
    }
    Q4KErrorSummary {
        rmse: sqrt_f64(total_sq / 256.0),
        max_abs_err: total_max,
        subblock_rmse: sb_rmse,
        subblock_max_err: sb_max,
        d_f32: fp16_to_f32(blk.d),
        dmin_f32: fp16_to_f32(blk.dmin),
    }
}

/// Deterministic zero-centered 256-weight vector with optional injected outlier weight.
pub fn demo_q4k_weights(outlier_mag: f32, outlier_idx: usize) -> [f32; 256] {
    let mut out = [0.0f32; 256];
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for slot in &mut out {
        // Approximate zero-centered bell curve via sum of 4 uniform draws in [-0.5, 0.5]
        let mut acc = 0.0f32;
        for _ in 0..4 {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            let u = ((z >> 40) as f32) / 16_777_216.0 - 0.5;
            acc += u;
        }
        *slot = acc * 0.8;
    }
    if outlier_mag.is_finite() && outlier_mag != 0.0 {
        out[outlier_idx & 255] = outlier_mag;
    }
    out
}
