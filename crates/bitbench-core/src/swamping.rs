use crate::{
    decode_scalar, decode_scalar_dyadic, encode_scalar_f64, Dyadic, EncodeOpts, RoundMode,
    ScalarFormat,
};

fn abs_f64(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & 0x7FFF_FFFF_FFFF_FFFF)
}

fn checked_shl_i128(v: i128, shift: u32) -> Option<i128> {
    if v == 0 || shift == 0 {
        return Some(v);
    }
    if shift >= 127 {
        return None;
    }
    let mag = v.unsigned_abs();
    if mag.leading_zeros() <= shift {
        return None;
    }
    let shifted = (mag << shift) as i128;
    Some(if v < 0 { -shifted } else { shifted })
}

/// Exact `#![no_std]` `i128 * 2^exp2` dyadic accumulator for ground-truth summation.
#[derive(Clone, Copy, Debug)]
pub struct ExactAccumulator {
    val: i128,
    exp2: i32,
    has_val: bool,
    exact: bool,
    non_finite: bool,
}

impl Default for ExactAccumulator {
    fn default() -> Self {
        Self::new()
    }
}

impl ExactAccumulator {
    pub const fn new() -> Self {
        Self {
            val: 0,
            exp2: 0,
            has_val: false,
            exact: true,
            non_finite: false,
        }
    }

    pub const fn is_exact(&self) -> bool {
        self.exact && !self.non_finite
    }

    pub fn add_f64(&mut self, x: f64) {
        if let Some(d) = Dyadic::from_f64(x) {
            self.add_dyadic(d);
        } else {
            self.non_finite = true;
            self.exact = false;
        }
    }

    pub fn add_dyadic(&mut self, d: Dyadic) {
        if self.non_finite || d.sig == 0 {
            return;
        }
        let tz = d.sig.trailing_zeros();
        let mut m = d.sig >> tz;
        let mut e = d.exp2.saturating_add(tz as i32);
        if m >= (1u128 << 126) {
            let s = (128 - m.leading_zeros()).saturating_sub(126);
            m >>= s;
            e = e.saturating_add(s as i32);
            self.exact = false;
        }
        let signed_m = if d.neg { -(m as i128) } else { m as i128 };
        if !self.has_val || self.val == 0 {
            self.val = signed_m;
            self.exp2 = e;
            self.has_val = true;
            return;
        }
        let stz = self.val.trailing_zeros();
        self.val >>= stz;
        self.exp2 = self.exp2.saturating_add(stz as i32);

        let min_e = self.exp2.min(e);
        let sh_a = self.exp2.saturating_sub(min_e) as u32;
        let sh_b = e.saturating_sub(min_e) as u32;
        if let (Some(a), Some(b)) = (
            checked_shl_i128(self.val, sh_a),
            checked_shl_i128(signed_m, sh_b),
        ) {
            if let Some(sum) = a.checked_add(b) {
                self.val = sum;
                self.exp2 = min_e;
                return;
            }
        }
        // Fallback if dynamic range exceeds 126 bits: preserve top precision without panic.
        self.exact = false;
        let max_e = self.exp2.max(e);
        let a = self.val >> (max_e.saturating_sub(self.exp2).min(127) as u32);
        let b = signed_m >> (max_e.saturating_sub(e).min(127) as u32);
        if let Some(sum) = a.checked_add(b) {
            self.val = sum;
            self.exp2 = max_e;
        } else {
            self.val = (a >> 1) + (b >> 1);
            self.exp2 = max_e.saturating_add(1);
        }
    }

    pub fn to_f64(&self) -> f64 {
        if self.non_finite {
            return f64::NAN;
        }
        if !self.has_val || self.val == 0 {
            return 0.0;
        }
        Dyadic {
            neg: self.val < 0,
            sig: self.val.unsigned_abs(),
            exp2: self.exp2,
        }
        .to_f64()
    }
}

fn quant_f64(fmt: ScalarFormat, v: f64) -> f64 {
    let bits = encode_scalar_f64(fmt, v, EncodeOpts::new(RoundMode::TiesToEven));
    let (cls, dy) = decode_scalar_dyadic(fmt, bits);
    match (cls, dy) {
        (_, Some(d)) => d.to_f64(),
        (crate::ValueClass::Infinity { neg: false }, None) => f64::INFINITY,
        (crate::ValueClass::Infinity { neg: true }, None) => f64::NEG_INFINITY,
        _ => f64::NAN,
    }
}

/// Single step in a floating-point swamping trace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwampStep {
    pub term: f64,
    pub naive: f64,
    pub kahan: f64,
    pub neumaier: f64,
    pub exact: f64,
    pub naive_abs_err: f64,
    pub neumaier_abs_err: f64,
}

impl SwampStep {
    pub const ZERO: Self = Self {
        term: 0.0,
        naive: 0.0,
        kahan: 0.0,
        neumaier: 0.0,
        exact: 0.0,
        naive_abs_err: 0.0,
        neumaier_abs_err: 0.0,
    };
}

/// Bounded `#![no_std]` trace of up to 256 summation steps.
#[derive(Clone, Copy, Debug)]
pub struct SwampTrace {
    pub steps: [SwampStep; 256],
    pub len: usize,
    pub exact_ok: bool,
}

/// Runs Naive, Kahan, Neumaier, and Exact `i128` summation over `terms` (clamped to 256).
pub fn run_swamping_trace(fmt: ScalarFormat, terms: &[f64]) -> SwampTrace {
    let n = terms.len().min(256);
    let mut steps = [SwampStep::ZERO; 256];
    let mut naive = 0.0f64;
    let mut k_sum = 0.0f64;
    let mut k_c = 0.0f64;
    let mut n_sum = 0.0f64;
    let mut n_c = 0.0f64;
    let mut exact = ExactAccumulator::new();

    for i in 0..n {
        let x = quant_f64(fmt, terms[i]);
        exact.add_f64(x);
        let ex_v = exact.to_f64();

        naive = quant_f64(fmt, naive + x);

        let ky = quant_f64(fmt, x - k_c);
        let kt = quant_f64(fmt, k_sum + ky);
        k_c = quant_f64(fmt, quant_f64(fmt, kt - k_sum) - ky);
        k_sum = kt;

        let nt = quant_f64(fmt, n_sum + x);
        let n_delta = if abs_f64(n_sum) >= abs_f64(x) {
            quant_f64(fmt, quant_f64(fmt, n_sum - nt) + x)
        } else {
            quant_f64(fmt, quant_f64(fmt, x - nt) + n_sum)
        };
        n_c = quant_f64(fmt, n_c + n_delta);
        n_sum = nt;
        let n_out = quant_f64(fmt, n_sum + n_c);

        steps[i] = SwampStep {
            term: x,
            naive,
            kahan: k_sum,
            neumaier: n_out,
            exact: ex_v,
            naive_abs_err: abs_f64(naive - ex_v),
            neumaier_abs_err: abs_f64(n_out - ex_v),
        };
    }
    SwampTrace {
        steps,
        len: n,
        exact_ok: exact.is_exact(),
    }
}

fn decode_finite_f64(fmt: ScalarFormat, bits: u64) -> Option<f64> {
    let (_, dy) = decode_scalar_dyadic(fmt, bits);
    dy.map(|d| d.to_f64())
}

/// Summary and 16-checkpoint drift curve of a 256-way `FP8` dot product.
#[derive(Clone, Copy, Debug)]
pub struct Dot256Report {
    pub fp8_acc: f64,
    pub fp16_acc: f64,
    pub fp32_acc: f64,
    pub fp32_neumaier: f64,
    pub exact: f64,
    pub fp8_abs_err: f64,
    pub fp16_abs_err: f64,
    pub fp32_abs_err: f64,
    pub fp32_neumaier_abs_err: f64,
    pub exact_ok: bool,
    pub fp8_stall_value: f64,
    pub fp8_stall_after_terms: u32,
    pub fp8_stall_ulp: f64,
    pub fp8_stall_min_step: f64,
    pub fp8_swamped_terms: u32,
    pub fp8_max_swamped_prod: f64,
    pub fp8_cancel_term: f64,
    pub checkpoints_fp8_err: [f64; 16],
    pub checkpoints_fp16_err: [f64; 16],
    pub checkpoints_fp32_err: [f64; 16],
}

/// Generates deterministic 256-element finite `OcpE4M3` or `OcpE5M2` vectors for dot-product drift.
pub fn generate_fp8_dot_vectors(fmt: ScalarFormat, seed: u32) -> ([u8; 256], [u8; 256]) {
    let mut a = [0u8; 256];
    let mut b = [0u8; 256];
    let mut st = u64::from(seed) ^ 0xA076_1D64_78BD_642F;
    let opts = EncodeOpts {
        round_mode: RoundMode::TiesToEven,
        ftz: false,
        saturate: true,
    };
    for i in 0..256 {
        st = st.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z1 = splitmix(st);
        st = st.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z2 = splitmix(st);
        // Mix a few large spikes with many small positive/negative products to highlight drift.
        let (va, vb) = if i == 0 {
            (16.0, 16.0) // +256.0 early spike pushes FP8 accumulator into coarse ULP regime
        } else if i == 255 {
            (-16.0, 16.0) // -256.0 cancels spike at the end, exposing swamped small terms
        } else {
            let u1 = (((z1 >> 40) as f64) / 16_777_216.0 - 0.35) * 3.0;
            let u2 = (((z2 >> 40) as f64) / 16_777_216.0 - 0.35) * 3.0;
            (u1, u2)
        };
        a[i] = encode_scalar_f64(fmt, va, opts) as u8;
        b[i] = encode_scalar_f64(fmt, vb, opts) as u8;
    }
    (a, b)
}

fn splitmix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Evaluates 256-way `FP8` dot product across FP8, FP16, FP32, Neumaier FP32, and Exact `i128`.
pub fn run_fp8_dot256(fmt: ScalarFormat, a: &[u8; 256], b: &[u8; 256]) -> Dot256Report {
    let mut fp8_acc = 0.0f64;
    let mut fp16_acc = 0.0f64;
    let mut fp32_acc = 0.0f64;
    let mut n_sum = 0.0f64;
    let mut n_c = 0.0f64;
    let mut exact = ExactAccumulator::new();
    let mut cp8 = [0.0f64; 16];
    let mut cp16 = [0.0f64; 16];
    let mut cp32 = [0.0f64; 16];

    let mut run_val = 0.0f64;
    let mut run_after = 0u32;
    let mut run_len = 0u32;
    let mut run_max_prod = 0.0f64;

    let mut best_val = 0.0f64;
    let mut best_after = 0u32;
    let mut best_len = 0u32;
    let mut best_max_prod = 0.0f64;
    let mut best_cancel = 0.0f64;

    for i in 0..256 {
        let (_, da) = decode_scalar_dyadic(fmt, u64::from(a[i]));
        let (_, db) = decode_scalar_dyadic(fmt, u64::from(b[i]));
        let prod_f = match (da, db) {
            (Some(xa), Some(xb)) => {
                let prod_d = Dyadic {
                    neg: xa.neg ^ xb.neg,
                    sig: xa.sig * xb.sig,
                    exp2: xa.exp2 + xb.exp2,
                };
                exact.add_dyadic(prod_d);
                prod_d.to_f64()
            }
            _ => {
                exact.add_f64(f64::NAN);
                f64::NAN
            }
        };
        let pq8 = quant_f64(fmt, prod_f);
        let next_fp8 = quant_f64(fmt, fp8_acc + pq8);
        if fp8_acc.is_finite() && fp8_acc != 0.0 && next_fp8 == fp8_acc && pq8.is_finite() {
            let ap = abs_f64(pq8);
            if run_len == 0 {
                run_val = fp8_acc;
                run_after = i as u32;
                run_len = 1;
                run_max_prod = ap;
            } else {
                run_len += 1;
                if ap > run_max_prod {
                    run_max_prod = ap;
                }
            }
        } else {
            if run_len > best_len {
                best_val = run_val;
                best_after = run_after;
                best_len = run_len;
                best_max_prod = run_max_prod;
                best_cancel = if pq8.is_finite() { pq8 } else { 0.0 };
            }
            run_len = 0;
        }
        fp8_acc = next_fp8;
        fp16_acc = quant_f64(
            ScalarFormat::Fp16,
            fp16_acc + quant_f64(ScalarFormat::Fp16, prod_f),
        );
        let p32 = quant_f64(ScalarFormat::Fp32, prod_f);
        fp32_acc = quant_f64(ScalarFormat::Fp32, fp32_acc + p32);

        let nt = quant_f64(ScalarFormat::Fp32, n_sum + p32);
        let nd = if abs_f64(n_sum) >= abs_f64(p32) {
            quant_f64(
                ScalarFormat::Fp32,
                quant_f64(ScalarFormat::Fp32, n_sum - nt) + p32,
            )
        } else {
            quant_f64(
                ScalarFormat::Fp32,
                quant_f64(ScalarFormat::Fp32, p32 - nt) + n_sum,
            )
        };
        n_c = quant_f64(ScalarFormat::Fp32, n_c + nd);
        n_sum = nt;

        if (i + 1) % 16 == 0 {
            let slot = (i + 1) / 16 - 1;
            let ex_v = exact.to_f64();
            cp8[slot] = abs_f64(fp8_acc - ex_v);
            cp16[slot] = abs_f64(fp16_acc - ex_v);
            cp32[slot] = abs_f64(fp32_acc - ex_v);
        }
    }
    if run_len > best_len {
        best_val = run_val;
        best_after = run_after;
        best_len = run_len;
        best_max_prod = run_max_prod;
        best_cancel = 0.0;
    }

    let (fp8_stall_ulp, fp8_stall_min_step) = if best_len > 0 {
        let stall_bits = encode_scalar_f64(fmt, best_val, EncodeOpts::new(RoundMode::TiesToEven));
        let stall_dec = decode_scalar(fmt, stall_bits);
        let ulp = if stall_dec.ulp_distance_f64.is_finite() {
            stall_dec.ulp_distance_f64
        } else {
            0.0
        };
        let mut min_step = f64::INFINITY;
        if let Some(pb) = stall_dec.prev_ulp_bits {
            if let Some(pv) = decode_finite_f64(fmt, pb) {
                let half = abs_f64(best_val - pv) * 0.5;
                if half < min_step {
                    min_step = half;
                }
            }
        }
        if let Some(nb) = stall_dec.next_ulp_bits {
            if let Some(nv) = decode_finite_f64(fmt, nb) {
                let half = abs_f64(nv - best_val) * 0.5;
                if half < min_step {
                    min_step = half;
                }
            }
        }
        (ulp, if min_step.is_finite() { min_step } else { 0.0 })
    } else {
        (0.0, 0.0)
    };

    let ex_v = exact.to_f64();
    let fp32_neumaier = quant_f64(ScalarFormat::Fp32, n_sum + n_c);
    Dot256Report {
        fp8_acc,
        fp16_acc,
        fp32_acc,
        fp32_neumaier,
        exact: ex_v,
        fp8_abs_err: abs_f64(fp8_acc - ex_v),
        fp16_abs_err: abs_f64(fp16_acc - ex_v),
        fp32_abs_err: abs_f64(fp32_acc - ex_v),
        fp32_neumaier_abs_err: abs_f64(fp32_neumaier - ex_v),
        exact_ok: exact.is_exact(),
        fp8_stall_value: best_val,
        fp8_stall_after_terms: best_after,
        fp8_stall_ulp,
        fp8_stall_min_step,
        fp8_swamped_terms: best_len,
        fp8_max_swamped_prod: best_max_prod,
        fp8_cancel_term: best_cancel,
        checkpoints_fp8_err: cp8,
        checkpoints_fp16_err: cp16,
        checkpoints_fp32_err: cp32,
    }
}
