use bitbench_core::fp8_mxfp4::MxFp4Block;
use bitbench_core::gguf_q4k::{
    demo_q4k_weights, evaluate_q4k_error, get_scale_min_k4, pack_scales_mins_k4, BlockQ4K,
};
use bitbench_core::swamping::{
    generate_fp8_dot_vectors, run_fp8_dot256, run_swamping_trace, ExactAccumulator,
};
use bitbench_core::{
    decode_scalar, encode_scalar_dyadic, encode_scalar_f64, Dyadic, EncodeOpts, RoundMode,
    ScalarFormat, ValueClass,
};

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

    // 256-way FP8 E4M3 and E5M2 dot-product drift: +256 early spike stalls accumulator at 256
    // for all 254 middle terms, then -256 cancels to 0.0 so |err| == exact.
    let (a, b) = generate_fp8_dot_vectors(ScalarFormat::OcpE4M3, 42);
    let report = run_fp8_dot256(ScalarFormat::OcpE4M3, &a, &b);
    assert!(report.exact_ok);
    assert_eq!(report.fp8_acc, 0.0);
    assert_eq!(report.fp8_abs_err, report.exact);
    assert_eq!(report.fp8_stall_value, 256.0);
    assert_eq!(report.fp8_stall_after_terms, 1);
    assert_eq!(report.fp8_stall_ulp, 32.0);
    assert_eq!(report.fp8_stall_min_step, 8.0);
    assert_eq!(report.fp8_swamped_terms, 254);
    assert_eq!(report.fp8_max_swamped_prod, 3.25);
    assert_eq!(report.fp8_cancel_term, -256.0);
    assert!(report.fp8_abs_err > report.fp32_abs_err);
    assert!(report.fp32_neumaier_abs_err <= report.fp32_abs_err + 1e-6);

    let (a5, b5) = generate_fp8_dot_vectors(ScalarFormat::OcpE5M2, 42);
    let r5 = run_fp8_dot256(ScalarFormat::OcpE5M2, &a5, &b5);
    assert!(r5.exact_ok);
    assert_eq!(r5.fp8_acc, 0.0);
    assert_eq!(r5.fp8_abs_err, r5.exact);
    assert_eq!(r5.fp8_stall_value, 256.0);
    assert_eq!(r5.fp8_stall_after_terms, 1);
    assert_eq!(r5.fp8_stall_ulp, 64.0);
    assert_eq!(r5.fp8_stall_min_step, 16.0);
    assert_eq!(r5.fp8_swamped_terms, 254);
    assert_eq!(r5.fp8_max_swamped_prod, 3.5);
    assert_eq!(r5.fp8_cancel_term, -256.0);
}

/// Independent verbatim reference port of `llama.cpp` `ggml-quants.c` `dequantize_row_q4_K`.
fn ref_dequantize_q4k(raw: &[u8; 144]) -> [f32; 256] {
    fn half_to_f32(h: u16) -> f32 {
        let s = ((h >> 15) & 1) as u32;
        let e = ((h >> 10) & 0x1F) as i32;
        let f = (h & 0x3FF) as u32;
        if e == 0 {
            let v = (f as f32) * 2.0_f32.powi(-24);
            if s != 0 {
                -v
            } else {
                v
            }
        } else if e == 31 {
            if f == 0 {
                if s != 0 {
                    f32::NEG_INFINITY
                } else {
                    f32::INFINITY
                }
            } else {
                f32::NAN
            }
        } else {
            let v = (1.0 + (f as f32) / 1024.0) * 2.0_f32.powi(e - 15);
            if s != 0 {
                -v
            } else {
                v
            }
        }
    }
    let d = half_to_f32(u16::from_le_bytes([raw[0], raw[1]]));
    let min = half_to_f32(u16::from_le_bytes([raw[2], raw[3]]));
    let sc = &raw[4..16];
    let q = &raw[16..144];
    let mut y = [0.0f32; 256];
    let mut is = 0usize;
    let mut q_idx = 0usize;
    let mut y_idx = 0usize;
    for _ in 0..4 {
        let (sc1, m1) = if is < 4 {
            (sc[is] & 63, sc[is + 4] & 63)
        } else {
            (
                (sc[is + 4] & 0xF) | ((sc[is - 4] >> 6) << 4),
                (sc[is + 4] >> 4) | ((sc[is] >> 6) << 4),
            )
        };
        let (sc2, m2) = if is + 1 < 4 {
            (sc[is + 1] & 63, sc[is + 5] & 63)
        } else {
            (
                (sc[is + 5] & 0xF) | ((sc[is - 3] >> 6) << 4),
                (sc[is + 5] >> 4) | ((sc[is + 1] >> 6) << 4),
            )
        };
        let d1 = d * (sc1 as f32);
        let min1 = min * (m1 as f32);
        let d2 = d * (sc2 as f32);
        let min2 = min * (m2 as f32);
        for l in 0..32 {
            y[y_idx] = d1 * ((q[q_idx + l] & 0xF) as f32) - min1;
            y_idx += 1;
        }
        for l in 0..32 {
            y[y_idx] = d2 * ((q[q_idx + l] >> 4) as f32) - min2;
            y_idx += 1;
        }
        q_idx += 32;
        is += 2;
    }
    y
}

#[test]
fn regressions_q4k_overflow_inf_and_scalar_edge_cases() {
    // Regression: dense 144-byte Q4_K block matches independent verbatim ggml-quants.c port across all 256 weights
    let mut raw = [0u8; 144];
    raw[0..2].copy_from_slice(&0x3666u16.to_le_bytes()); // d ~= 0.4
    raw[2..4].copy_from_slice(&0x3200u16.to_le_bytes()); // dmin = 0.1875
    raw[4..16].copy_from_slice(&[
        0xD7, 0x92, 0x6B, 0xFE, 0x4C, 0xA1, 0x7E, 0xC3, 0x5A, 0xE4, 0x19, 0x8F,
    ]);
    for (i, slot) in raw[16..144].iter_mut().enumerate() {
        *slot = ((i * 37 + 13) & 0xFF) as u8;
    }
    let expected = ref_dequantize_q4k(&raw);
    let mut got = [0.0f32; 256];
    BlockQ4K::from_bytes(&raw).dequantize_f32(&mut got);
    for i in 0..256 {
        assert_eq!(
            got[i].to_bits(),
            expected[i].to_bits(),
            "Q4_K weight {i} mismatch vs reference"
        );
    }

    // Regression: extreme f32::MAX / -f32::MAX in one sub-block never poisons outputs to NaN
    let mut extreme = [0.5f32; 256];
    extreme[0] = f32::MAX;
    extreme[1] = -f32::MAX;
    let blk_ext = BlockQ4K::quantize_f32(&extreme);
    let mut dq_ext = [0.0f32; 256];
    blk_ext.dequantize_f32(&mut dq_ext);
    for (i, &w) in dq_ext.iter().enumerate() {
        assert!(
            w.is_finite(),
            "weight {i} became non-finite ({w}) on extreme f32 span"
        );
    }

    // Regression: +Inf weight quantizes to top of range (q=15), NaN maps to 0
    let mut inf_w = [1.0f32; 256];
    inf_w[0] = -2.0;
    inf_w[1] = 4.0;
    inf_w[2] = f32::INFINITY;
    inf_w[3] = f32::NAN;
    let blk_inf = BlockQ4K::quantize_f32(&inf_w);
    assert_eq!(blk_inf.qs[2] & 0x0F, 15, "+Inf must saturate to q=15");
    assert_eq!(blk_inf.qs[3] & 0x0F, 0, "NaN must map to q=0");

    // Regression: OCP E5M2 SATFINITE clamps +/-Inf to +/-57344.0 (0x7B / 0xFB)
    let sat = EncodeOpts {
        round_mode: RoundMode::TiesToEven,
        ftz: false,
        saturate: true,
    };
    assert_eq!(
        encode_scalar_f64(ScalarFormat::OcpE5M2, f64::INFINITY, sat),
        0x7B
    );
    assert_eq!(
        encode_scalar_f64(ScalarFormat::OcpE5M2, f64::NEG_INFINITY, sat),
        0xFB
    );

    // Regression: Posit16 nonzero < minpos never underflows to 0 under any rounding mode
    let tiny = Dyadic {
        neg: false,
        sig: 1,
        exp2: -40,
    };
    let tiny_neg = Dyadic {
        neg: true,
        sig: 1,
        exp2: -40,
    };
    for rm in [
        RoundMode::TiesToEven,
        RoundMode::TowardZero,
        RoundMode::TowardNegInf,
        RoundMode::TowardPosInf,
        RoundMode::TiesAwayFromZero,
    ] {
        assert_eq!(
            encode_scalar_dyadic(ScalarFormat::Posit16Es1, tiny, EncodeOpts::new(rm)),
            0x0001
        );
        assert_eq!(
            encode_scalar_dyadic(ScalarFormat::Posit16Es1, tiny_neg, EncodeOpts::new(rm)),
            0xFFFF
        );
    }

    // Regression: MXFP4 scaled category reports Normal for 0.5 * 2^127 and Subnormal only at scale=0
    assert_eq!(
        decode_scalar(ScalarFormat::OcpMxFp4, 0xFE1).category,
        ValueClass::Normal
    );
    assert_eq!(
        decode_scalar(ScalarFormat::OcpMxFp4, 0x001).category,
        ValueClass::Subnormal
    );

    // Regression: synthetic extreme Dyadic exponents do not panic or wrap in debug/release
    let huge = Dyadic {
        neg: false,
        sig: 3,
        exp2: i32::MAX - 1,
    };
    let tiny_exp = Dyadic {
        neg: false,
        sig: 3,
        exp2: i32::MIN + 1,
    };
    let _ = encode_scalar_dyadic(
        ScalarFormat::Fp64,
        huge,
        EncodeOpts::new(RoundMode::TiesToEven),
    );
    let _ = encode_scalar_dyadic(
        ScalarFormat::Fp64,
        tiny_exp,
        EncodeOpts::new(RoundMode::TiesToEven),
    );
    let _ = encode_scalar_dyadic(
        ScalarFormat::Posit16Es1,
        huge,
        EncodeOpts::new(RoundMode::TiesToEven),
    );
    let _ = encode_scalar_dyadic(
        ScalarFormat::OcpMxFp4,
        huge,
        EncodeOpts::new(RoundMode::TiesToEven),
    );
    let mut acc = ExactAccumulator::new();
    acc.add_dyadic(huge);
    acc.add_dyadic(tiny_exp);
    assert!(!acc.is_exact());
}
