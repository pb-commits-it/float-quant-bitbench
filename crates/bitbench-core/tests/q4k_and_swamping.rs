use bitbench_core::fp8_mxfp4::MxFp4Block;
use bitbench_core::gguf_q4k::{
    demo_q4k_weights, evaluate_q4k_error, get_scale_min_k4, pack_scales_mins_k4, BlockQ4K,
};
use bitbench_core::swamping::{
    generate_fp8_dot_vectors, run_fp8_dot256, run_swamping_trace, ExactAccumulator,
};
use bitbench_core::{Dyadic, EncodeOpts, RoundMode, ScalarFormat};

#[test]
fn q4k_golden_ggml_quants_byte_vector_and_subtraction_sign() {
    assert_eq!(core::mem::size_of::<BlockQ4K>(), 144);

    // Golden 144-byte vector derived directly from llama.cpp ggml-quants.c:
    // d = 0.5 (FP16 0x3800 LE), dmin = 0.25 (FP16 0x3400 LE)
    // sc = [1, 5, 17, 63, 19, 37, 50, 62], m = [0, 3, 21, 45, 29, 41, 55, 61]
    let mut raw = [0u8; 144];
    raw[0..2].copy_from_slice(&0x3800u16.to_le_bytes());
    raw[2..4].copy_from_slice(&0x3400u16.to_le_bytes());
    raw[4..16].copy_from_slice(&[
        0x41, 0x85, 0xD1, 0xFF, 0x40, 0x83, 0xD5, 0xED, 0xD3, 0x95, 0x72, 0xDE,
    ]);
    raw[16] = 0xB4; // g=0, l=0: w[0] q=4, w[32] q=11
    raw[16 + 64] = 0x97; // g=2, l=0: w[128] q=7, w[160] q=9
    raw[16 + 127] = 0xF0; // g=3, l=31: w[223] q=0, w[255] q=15

    let blk = BlockQ4K::from_bytes(&raw);
    assert_eq!(blk.to_bytes(), raw);

    let exp_sc = [1u8, 5, 17, 63, 19, 37, 50, 62];
    let exp_m = [0u8, 3, 21, 45, 29, 41, 55, 61];
    assert_eq!(pack_scales_mins_k4(&exp_sc, &exp_m), blk.scales);
    for j in 0..8 {
        assert_eq!(get_scale_min_k4(j, &blk.scales), (exp_sc[j], exp_m[j]));
    }

    let mut out = [0.0f32; 256];
    blk.dequantize_f32(&mut out);
    // Exact w = d * sc * q - dmin * m (subtraction!)
    assert_eq!(out[0], 2.0);
    assert_eq!(out[32], 26.75);
    assert_eq!(out[128], 59.25);
    assert_eq!(out[160], 156.25);
    assert_eq!(out[223], -13.75);
    assert_eq!(out[255], 449.75);
}

#[test]
fn q4k_outlier_spike_degrades_superblock_error() {
    let clean_w = demo_q4k_weights(0.0, 0);
    let spike_w = demo_q4k_weights(24.0, 0);
    let clean_blk = BlockQ4K::quantize_f32(&clean_w);
    let spike_blk = BlockQ4K::quantize_f32(&spike_w);
    let clean_err = evaluate_q4k_error(&clean_w, &clean_blk);
    let spike_err = evaluate_q4k_error(&spike_w, &spike_blk);
    assert!(spike_err.d_f32 > clean_err.d_f32 * 4.0);
    assert!(spike_err.rmse > clean_err.rmse * 3.0);
    assert!(spike_err.subblock_rmse[0] > clean_err.subblock_rmse[0] * 3.0);
}

#[test]
fn mxfp4_block_e8m0_0xff_poisons_all_32_elements_to_nan() {
    assert_eq!(core::mem::size_of::<MxFp4Block>(), 17);
    let nan_blk = MxFp4Block {
        scale_e8m0: 0xFF,
        packed_e2m1: [0x20; 16], // includes +0.0 and +1.0 nibbles
    };
    let mut out = [0.0f64; 32];
    nan_blk.dequantize_f64(&mut out);
    for (i, &v) in out.iter().enumerate() {
        assert!(v.is_nan(), "element {i} must be NaN when E8M0 == 0xFF");
    }

    // Valid quantization round-trip for exact E2M1 multiples scaled by 2^3 = 8.0
    let mut vals = [0.0f64; 32];
    for (i, slot) in vals.iter_mut().enumerate() {
        let base = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0][i % 8];
        *slot = if i >= 16 { -base * 8.0 } else { base * 8.0 };
    }
    let blk = MxFp4Block::quantize_f64(&vals, EncodeOpts::new(RoundMode::TiesToEven));
    assert_ne!(blk.scale_e8m0, 0xFF);
    blk.dequantize_f64(&mut out);
    for i in 0..32 {
        assert_eq!(
            out[i], vals[i],
            "exact MXFP4 block round-trip mismatch at {i}"
        );
    }
}

#[test]
fn swamping_1e8_plus_1_minus_1e8_and_fp8_dot256_drift() {
    // Classic FP32 swamping: ULP(1e8) = 8.0 -> 1e8 + 1.0 - 1e8 == 0.0 in naive FP32!
    let terms = [1e8_f64, 1.0, -1e8_f64];
    let trace = run_swamping_trace(ScalarFormat::Fp32, &terms);
    assert_eq!(trace.len, 3);
    let last = trace.steps[2];
    assert_eq!(last.naive, 0.0, "naive FP32 must swamp 1.0 completely");
    assert_eq!(last.neumaier, 1.0, "Neumaier FP32 must preserve 1.0");
    assert_eq!(
        last.exact, 1.0,
        "exact i128 dyadic accumulator must equal 1.0"
    );
    assert_eq!(last.naive_abs_err, 1.0);
    assert_eq!(last.neumaier_abs_err, 0.0);

    // Monotonic Kahan test: 1e8 + 104 * 1.0 (100_000_104 is exact in FP32, ULP=8):
    // naive loses all 104, Kahan hits 100_000_104.0 exact!
    let mut mono = [1.0f64; 105];
    mono[0] = 1e8;
    let mtrace = run_swamping_trace(ScalarFormat::Fp32, &mono);
    let mlast = mtrace.steps[104];
    assert_eq!(mlast.naive, 1e8);
    assert_eq!(mlast.kahan, 1e8 + 104.0);
    assert_eq!(mlast.exact, 1e8 + 104.0);

    // ExactAccumulator direct dyadic verification
    let mut acc = ExactAccumulator::new();
    acc.add_dyadic(Dyadic::from_f64(1e8).unwrap());
    acc.add_dyadic(Dyadic::from_f64(1.0).unwrap());
    acc.add_dyadic(Dyadic::from_f64(-1e8).unwrap());
    assert!(acc.is_exact());
    assert_eq!(acc.to_f64(), 1.0);

    // 256-way FP8 E4M3 dot-product drift: pure E4M3 saturates/drifts far worse than FP32/exact
    let (a, b) = generate_fp8_dot_vectors(ScalarFormat::OcpE4M3, 42);
    let report = run_fp8_dot256(ScalarFormat::OcpE4M3, &a, &b);
    assert!(report.exact_ok);
    assert!(report.fp8_abs_err > report.fp32_abs_err);
    assert!(report.fp32_neumaier_abs_err <= report.fp32_abs_err + 1e-6);
}
