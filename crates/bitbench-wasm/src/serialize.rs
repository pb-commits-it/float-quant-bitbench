use bitbench_core::gguf_q4k::{demo_q4k_weights, evaluate_q4k_error, get_scale_min_k4, BlockQ4K};
use bitbench_core::swamping::{generate_fp8_dot_vectors, run_fp8_dot256, run_swamping_trace};
use bitbench_core::{
    decode_scalar, posit16_layout, DecodedScalar, MxFp4Block, ScalarFormat, ValueClass,
};

use crate::json::JsonWriter;

pub fn write_decoded_scalar(w: &mut JsonWriter<'_>, fmt: ScalarFormat, dec: &DecodedScalar) {
    let width = fmt.bit_width();
    w.raw("{");
    w.key("bit_width", false);
    w.u64_val(u64::from(width));
    w.key("raw_bits_hex", true);
    w.hex_u64_str(dec.raw_bits, width);
    w.key("bits_lo", true);
    w.u64_val(dec.raw_bits & 0xFFFF_FFFF);
    w.key("bits_hi", true);
    w.u64_val(dec.raw_bits >> 32);
    w.key("category", true);
    match dec.category {
        ValueClass::Zero { neg } => {
            w.string("Zero");
            w.key("neg", true);
            w.bool_val(neg);
        }
        ValueClass::Subnormal => w.string("Subnormal"),
        ValueClass::Normal => w.string("Normal"),
        ValueClass::Infinity { neg } => {
            w.string("Infinity");
            w.key("neg", true);
            w.bool_val(neg);
        }
        ValueClass::NaN { quiet, payload } => {
            w.string("NaN");
            w.key("quiet", true);
            w.bool_val(quiet);
            w.key("payload", true);
            w.u64_val(payload);
        }
        ValueClass::NaR => w.string("NaR"),
    }
    w.key("exact_decimal", true);
    w.string(dec.exact_decimal.as_str());
    w.key("exact_len", true);
    w.u64_val(dec.exact_decimal.len() as u64);
    w.key("prev_ulp_bits", true);
    match dec.prev_ulp_bits {
        Some(b) => w.hex_u64_str(b, width),
        None => w.raw("null"),
    }
    w.key("next_ulp_bits", true);
    match dec.next_ulp_bits {
        Some(b) => w.hex_u64_str(b, width),
        None => w.raw("null"),
    }
    w.key("ulp_distance_f64", true);
    w.f64_val(dec.ulp_distance_f64);
    if fmt == ScalarFormat::Posit16Es1 {
        let lay = posit16_layout(dec.raw_bits as u16);
        w.key("posit_layout", true);
        w.raw("{\"regime_bits\":");
        w.u64_val(u64::from(lay.regime_bits));
        w.raw(",\"exp_bits\":");
        w.u64_val(u64::from(lay.exp_bits));
        w.raw(",\"frac_bits\":");
        w.u64_val(u64::from(lay.frac_bits));
        w.raw(",\"regime_k\":");
        w.i64_val(i64::from(lay.regime_k));
        w.byte(b'}');
    }
    w.byte(b'}');
}

pub fn write_mxfp4_block(w: &mut JsonWriter<'_>, blk: &MxFp4Block) {
    let mut vals = [0.0f64; 32];
    blk.dequantize_f64(&mut vals);
    w.raw("{");
    w.key("scale_e8m0", false);
    w.u64_val(u64::from(blk.scale_e8m0));
    w.key("is_nan_scale", true);
    w.bool_val(blk.scale_e8m0 == 0xFF);
    w.key("scale_exp2", true);
    if blk.scale_e8m0 == 0xFF {
        w.raw("null");
    } else {
        w.i64_val(i64::from(blk.scale_e8m0) - 127);
    }
    w.key("values", true);
    w.byte(b'[');
    for (i, &v) in vals.iter().enumerate() {
        if i > 0 {
            w.byte(b',');
        }
        w.f64_val(v);
    }
    w.raw("]}");
}

pub fn write_q4k_block(w: &mut JsonWriter<'_>, blk: &BlockQ4K) {
    let mut weights = [0.0f32; 256];
    blk.dequantize_f32(&mut weights);
    let d_dec = decode_scalar(ScalarFormat::Fp16, u64::from(blk.d));
    let dmin_dec = decode_scalar(ScalarFormat::Fp16, u64::from(blk.dmin));
    w.raw("{");
    w.key("d_hex", false);
    w.hex_u64_str(u64::from(blk.d), 16);
    w.key("d_exact", true);
    w.string(d_dec.exact_decimal.as_str());
    w.key("dmin_hex", true);
    w.hex_u64_str(u64::from(blk.dmin), 16);
    w.key("dmin_exact", true);
    w.string(dmin_dec.exact_decimal.as_str());
    w.key("subblocks", true);
    w.byte(b'[');
    for j in 0..8 {
        if j > 0 {
            w.byte(b',');
        }
        let (sc, m) = get_scale_min_k4(j, &blk.scales);
        w.raw("{\"sc\":");
        w.u64_val(u64::from(sc));
        w.raw(",\"m\":");
        w.u64_val(u64::from(m));
        w.byte(b'}');
    }
    w.raw("]");
    w.key("weights", true);
    w.byte(b'[');
    for (i, &wt) in weights.iter().enumerate() {
        if i > 0 {
            w.byte(b',');
        }
        w.f64_val(f64::from(wt));
    }
    w.raw("]}");
}

pub fn write_q4k_outlier_demo(
    w: &mut JsonWriter<'_>,
    outlier_mag: f32,
    outlier_idx: usize,
    raw_out: &mut [u8; 144],
) {
    let orig = demo_q4k_weights(outlier_mag, outlier_idx);
    let blk = BlockQ4K::quantize_f32(&orig);
    *raw_out = blk.to_bytes();
    let err = evaluate_q4k_error(&orig, &blk);
    let mut dq = [0.0f32; 256];
    blk.dequantize_f32(&mut dq);

    w.raw("{");
    w.key("raw_hex", false);
    w.hex_bytes_str(raw_out);
    w.key("d_f32", true);
    w.f64_val(f64::from(err.d_f32));
    w.key("dmin_f32", true);
    w.f64_val(f64::from(err.dmin_f32));
    w.key("rmse", true);
    w.f64_val(err.rmse);
    w.key("max_abs_err", true);
    w.f64_val(err.max_abs_err);
    w.key("subblock_rmse", true);
    w.byte(b'[');
    for (i, &v) in err.subblock_rmse.iter().enumerate() {
        if i > 0 {
            w.byte(b',');
        }
        w.f64_val(v);
    }
    w.raw("]");
    w.key("subblock_max_err", true);
    w.byte(b'[');
    for (i, &v) in err.subblock_max_err.iter().enumerate() {
        if i > 0 {
            w.byte(b',');
        }
        w.f64_val(v);
    }
    w.raw("]");
    w.key("subblocks", true);
    w.byte(b'[');
    for j in 0..8 {
        if j > 0 {
            w.byte(b',');
        }
        let (sc, m) = get_scale_min_k4(j, &blk.scales);
        w.raw("{\"sc\":");
        w.u64_val(u64::from(sc));
        w.raw(",\"m\":");
        w.u64_val(u64::from(m));
        w.byte(b'}');
    }
    w.raw("]}");
}

pub fn write_swamping_classic(
    w: &mut JsonWriter<'_>,
    fmt: ScalarFormat,
    big: f64,
    small: f64,
    small_count: usize,
) {
    let mut terms = [0.0f64; 256];
    let total = small_count + 2;
    terms[0] = big;
    for slot in terms.iter_mut().skip(1).take(small_count) {
        *slot = small;
    }
    terms[total - 1] = -big;
    let trace = run_swamping_trace(fmt, &terms[..total]);
    w.raw("{");
    w.key("exact_ok", false);
    w.bool_val(trace.exact_ok);
    w.key("steps", true);
    w.byte(b'[');
    for (i, st) in trace.steps.iter().enumerate().take(trace.len) {
        if i > 0 {
            w.byte(b',');
        }
        w.raw("{\"term\":");
        w.f64_val(st.term);
        w.raw(",\"naive\":");
        w.f64_val(st.naive);
        w.raw(",\"kahan\":");
        w.f64_val(st.kahan);
        w.raw(",\"neumaier\":");
        w.f64_val(st.neumaier);
        w.raw(",\"exact\":");
        w.f64_val(st.exact);
        w.raw(",\"naive_abs_err\":");
        w.f64_val(st.naive_abs_err);
        w.raw(",\"neumaier_abs_err\":");
        w.f64_val(st.neumaier_abs_err);
        w.byte(b'}');
    }
    w.raw("]}");
}

pub fn write_fp8_dot256(w: &mut JsonWriter<'_>, fmt: ScalarFormat, seed: u32) {
    let (a, b) = generate_fp8_dot_vectors(fmt, seed);
    let r = run_fp8_dot256(fmt, &a, &b);
    w.raw("{");
    w.key("exact_ok", false);
    w.bool_val(r.exact_ok);
    w.key("fp8_acc", true);
    w.f64_val(r.fp8_acc);
    w.key("fp16_acc", true);
    w.f64_val(r.fp16_acc);
    w.key("fp32_acc", true);
    w.f64_val(r.fp32_acc);
    w.key("fp32_neumaier", true);
    w.f64_val(r.fp32_neumaier);
    w.key("exact", true);
    w.f64_val(r.exact);
    w.key("fp8_abs_err", true);
    w.f64_val(r.fp8_abs_err);
    w.key("fp16_abs_err", true);
    w.f64_val(r.fp16_abs_err);
    w.key("fp32_abs_err", true);
    w.f64_val(r.fp32_abs_err);
    w.key("fp32_neumaier_abs_err", true);
    w.f64_val(r.fp32_neumaier_abs_err);
    w.key("fp8_stall_value", true);
    w.f64_val(r.fp8_stall_value);
    w.key("fp8_stall_after_terms", true);
    w.u64_val(u64::from(r.fp8_stall_after_terms));
    w.key("fp8_stall_ulp", true);
    w.f64_val(r.fp8_stall_ulp);
    w.key("fp8_stall_min_step", true);
    w.f64_val(r.fp8_stall_min_step);
    w.key("fp8_swamped_terms", true);
    w.u64_val(u64::from(r.fp8_swamped_terms));
    w.key("fp8_max_swamped_prod", true);
    w.f64_val(r.fp8_max_swamped_prod);
    w.key("fp8_cancel_term", true);
    w.f64_val(r.fp8_cancel_term);
    w.key("checkpoints_fp8_err", true);
    w.byte(b'[');
    for (i, &v) in r.checkpoints_fp8_err.iter().enumerate() {
        if i > 0 {
            w.byte(b',');
        }
        w.f64_val(v);
    }
    w.raw("]");
    w.key("checkpoints_fp16_err", true);
    w.byte(b'[');
    for (i, &v) in r.checkpoints_fp16_err.iter().enumerate() {
        if i > 0 {
            w.byte(b',');
        }
        w.f64_val(v);
    }
    w.raw("]");
    w.key("checkpoints_fp32_err", true);
    w.byte(b'[');
    for (i, &v) in r.checkpoints_fp32_err.iter().enumerate() {
        if i > 0 {
            w.byte(b',');
        }
        w.f64_val(v);
    }
    w.raw("]}");
}
