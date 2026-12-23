use bitbench_core::{
    decode_scalar, decode_scalar_dyadic, encode_scalar_dyadic, encode_scalar_f64, Dyadic,
    EncodeOpts, RoundMode, ScalarFormat, ValueClass,
};

const ALL_MODES: [RoundMode; 5] = [
    RoundMode::TiesToEven,
    RoundMode::TowardZero,
    RoundMode::TowardNegInf,
    RoundMode::TowardPosInf,
    RoundMode::TiesAwayFromZero,
];

/// Independent big-int oracle: verifies `exact_decimal` equals `(-1)^neg * sig * 2^exp2` exactly.
fn assert_decimal_matches_dyadic(dec: &str, d: Dyadic) {
    if d.sig == 0 {
        let expected = if d.neg { "-0" } else { "0" };
        assert_eq!(dec, expected, "zero decimal mismatch");
        return;
    }
    let (neg, body) = match dec.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, dec),
    };
    assert_eq!(neg, d.neg, "sign mismatch for {dec}");
    let (int_part, frac_part) = match body.split_once('.') {
        Some((i, f)) => (i, f),
        None => (body, ""),
    };
    let k_dec = frac_part.len() as i32;
    // Compare decimal integer `D = parse(int_part + frac_part)` against `d.sig * 2^d.exp2 * 10^k_dec`
    // i.e., `D * 2^(-e) == sig * 5^k_dec` (when e < 0) or `D == sig * 2^e * 10^k_dec` (when e >= 0).
    let tz = d.sig.trailing_zeros();
    let m = d.sig >> tz;
    let e = d.exp2 + (tz as i32);
    if e >= 0 {
        assert_eq!(
            k_dec, 0,
            "integer dyadic must not have decimal point: {dec}"
        );
        let rhs = mul_pow_small(m, 2, e as u32);
        assert_eq!(body, rhs, "exact integer expansion mismatch");
    } else {
        let k = (-e) as u32;
        assert_eq!(k_dec as u32, k, "fractional digit count mismatch for {dec}");
        let rhs = mul_pow_small(m, 5, k);
        let digits: String = format!("{int_part}{frac_part}")
            .trim_start_matches('0')
            .to_string();
        assert_eq!(digits, rhs, "exact fractional digits mismatch for {dec}");
    }
}

/// Independent base-10 string for `m * base^pow` (base in {2, 5}) using Vec<u8> decimal digits.
fn mul_pow_small(m: u128, base: u32, pow: u32) -> String {
    let mut digits: Vec<u8> = Vec::new();
    let mut x = m;
    while x > 0 {
        digits.push((x % 10) as u8);
        x /= 10;
    }
    if digits.is_empty() {
        return "0".to_string();
    }
    for _ in 0..pow {
        let mut carry = 0u32;
        for d in &mut digits {
            let v = (*d as u32) * base + carry;
            *d = (v % 10) as u8;
            carry = v / 10;
        }
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    digits.iter().rev().map(|&d| (b'0' + d) as char).collect()
}

fn oracle_ieee(
    bits: u64,
    exp_bits: u32,
    mant_bits: u32,
    bias: i32,
    e4m3: bool,
) -> (ValueClass, Option<Dyadic>) {
    let neg = ((bits >> (exp_bits + mant_bits)) & 1) != 0;
    let exp_mask = (1u64 << exp_bits) - 1;
    let mant_mask = (1u64 << mant_bits) - 1;
    let exp = ((bits >> mant_bits) & exp_mask) as i32;
    let frac = bits & mant_mask;
    if exp == 0 {
        if frac == 0 {
            (
                ValueClass::Zero { neg },
                Some(Dyadic {
                    neg,
                    sig: 0,
                    exp2: 0,
                }),
            )
        } else {
            (
                ValueClass::Subnormal,
                Some(Dyadic {
                    neg,
                    sig: frac as u128,
                    exp2: 1 - bias - (mant_bits as i32),
                }),
            )
        }
    } else if exp == (exp_mask as i32) {
        if e4m3 {
            if frac == mant_mask {
                (
                    ValueClass::NaN {
                        quiet: true,
                        payload: 0,
                    },
                    None,
                )
            } else {
                let sig = ((1u64 << mant_bits) | frac) as u128;
                (
                    ValueClass::Normal,
                    Some(Dyadic {
                        neg,
                        sig,
                        exp2: exp - bias - (mant_bits as i32),
                    }),
                )
            }
        } else if frac == 0 {
            (ValueClass::Infinity { neg }, None)
        } else {
            let qbit = 1u64 << (mant_bits - 1);
            (
                ValueClass::NaN {
                    quiet: (frac & qbit) != 0,
                    payload: frac & (qbit - 1),
                },
                None,
            )
        }
    } else {
        let sig = ((1u64 << mant_bits) | frac) as u128;
        (
            ValueClass::Normal,
            Some(Dyadic {
                neg,
                sig,
                exp2: exp - bias - (mant_bits as i32),
            }),
        )
    }
}

fn oracle_posit16(bits: u16) -> (ValueClass, Option<Dyadic>) {
    if bits == 0x0000 {
        return (
            ValueClass::Zero { neg: false },
            Some(Dyadic {
                neg: false,
                sig: 0,
                exp2: 0,
            }),
        );
    }
    if bits == 0x8000 {
        return (ValueClass::NaR, None);
    }
    let neg = (bits & 0x8000) != 0;
    let mag = if neg { bits.wrapping_neg() } else { bits };
    let r_bit = (mag >> 14) & 1;
    let mut m = 0u32;
    for idx in (0..15).rev() {
        if ((mag >> idx) & 1) == r_bit {
            m += 1;
        } else {
            break;
        }
    }
    let k: i32 = if r_bit == 1 {
        (m as i32) - 1
    } else {
        -(m as i32)
    };
    let reg_bits = (m + 1).min(15);
    let rem_bits = 15 - reg_bits;
    let (exp_bit, frac_bits, frac) = if rem_bits >= 1 {
        let e = ((mag >> (rem_bits - 1)) & 1) as i32;
        let fb = rem_bits - 1;
        let f = mag & ((1u16 << fb) - 1);
        (e, fb, f)
    } else {
        (0, 0, 0)
    };
    let sig = ((1u64 << frac_bits) | (frac as u64)) as u128;
    let exp2 = 2 * k + exp_bit - (frac_bits as i32);
    (ValueClass::Normal, Some(Dyadic { neg, sig, exp2 }))
}

fn check_exhaustive_format(
    fmt: ScalarFormat,
    total: u64,
    oracle: fn(u64) -> (ValueClass, Option<Dyadic>),
) {
    let mut finite_sorted: Vec<(Dyadic, u64)> = Vec::new();
    for bits in 0..total {
        let (exp_cls, exp_d) = oracle(bits);
        let (got_cls, got_d) = decode_scalar_dyadic(fmt, bits);
        assert_eq!(got_cls, exp_cls, "class mismatch {fmt:?} bits=0x{bits:x}");
        let dec = decode_scalar(fmt, bits);
        assert_eq!(dec.category, exp_cls);
        if let Some(ed) = exp_d {
            let gd = got_d.expect("expected finite dyadic");
            assert_eq!(
                gd.cmp_exact(ed),
                core::cmp::Ordering::Equal,
                "value mismatch {fmt:?} 0x{bits:x}"
            );
            if ed.sig != 0 || !ed.neg {
                finite_sorted.push((ed, bits));
            }
            // Verify exact decimal on all 8-bit states and sampled/boundary 16-bit states
            if total <= 256
                || bits < 64
                || bits > total - 64
                || (bits & 0xFF) == 0
                || (bits & 0xFF) == 0x7F
            {
                assert_decimal_matches_dyadic(dec.exact_decimal.as_str(), ed);
            }
            // Exact round-trip under all 5 rounding modes
            for rm in ALL_MODES {
                let re = encode_scalar_dyadic(
                    fmt,
                    ed,
                    EncodeOpts {
                        round_mode: rm,
                        ftz: false,
                        saturate: false,
                    },
                );
                let (_, rd) = decode_scalar_dyadic(fmt, re);
                let rd = rd.expect("round-trip finite");
                assert_eq!(
                    rd.cmp_exact(ed),
                    core::cmp::Ordering::Equal,
                    "round-trip mismatch {fmt:?} 0x{bits:x} {rm:?}"
                );
            }
        } else {
            assert!(got_d.is_none());
            assert!(dec.prev_ulp_bits.is_none() && dec.next_ulp_bits.is_none());
        }
    }
    finite_sorted.sort_by(|a, b| a.0.cmp_exact(b.0));
    for i in 0..finite_sorted.len() {
        let (cur_d, bits) = finite_sorted[i];
        let dec = decode_scalar(fmt, bits);
        if i == 0 {
            assert_eq!(
                dec.prev_ulp_bits, None,
                "min finite prev must be None {fmt:?}"
            );
        } else {
            let p = dec.prev_ulp_bits.expect("prev_ulp_bits");
            let (_, pd) = decode_scalar_dyadic(fmt, p);
            assert_eq!(
                pd.unwrap().cmp_exact(finite_sorted[i - 1].0),
                core::cmp::Ordering::Equal,
                "prev mismatch {fmt:?} 0x{bits:x}"
            );
            assert_eq!(pd.unwrap().cmp_exact(cur_d), core::cmp::Ordering::Less);
        }
        if i + 1 == finite_sorted.len() {
            assert_eq!(
                dec.next_ulp_bits, None,
                "max finite next must be None {fmt:?}"
            );
        } else {
            let n = dec.next_ulp_bits.expect("next_ulp_bits");
            let (_, nd) = decode_scalar_dyadic(fmt, n);
            assert_eq!(
                nd.unwrap().cmp_exact(finite_sorted[i + 1].0),
                core::cmp::Ordering::Equal,
                "next mismatch {fmt:?} 0x{bits:x}"
            );
            assert_eq!(nd.unwrap().cmp_exact(cur_d), core::cmp::Ordering::Greater);
        }
    }
}

#[test]
fn exhaustive_8bit_and_16bit_oracles() {
    check_exhaustive_format(ScalarFormat::OcpE4M3, 256, |b| {
        oracle_ieee(b, 4, 3, 7, true)
    });
    check_exhaustive_format(ScalarFormat::OcpE5M2, 256, |b| {
        oracle_ieee(b, 5, 2, 15, false)
    });
    check_exhaustive_format(ScalarFormat::Fp16, 65_536, |b| {
        oracle_ieee(b, 5, 10, 15, false)
    });
    check_exhaustive_format(ScalarFormat::Bf16, 65_536, |b| {
        oracle_ieee(b, 8, 7, 127, false)
    });
    check_exhaustive_format(ScalarFormat::Posit16Es1, 65_536, |b| {
        oracle_posit16(b as u16)
    });
}

#[test]
fn fp64_fp32_extreme_exact_decimals_and_rounding_modes() {
    // FP64 smallest subnormal: 2^-1074 = 1,076 chars exact; negative = 1,077 chars exact.
    let min_sub_pos = decode_scalar(ScalarFormat::Fp64, 1);
    assert_eq!(min_sub_pos.category, ValueClass::Subnormal);
    assert_eq!(min_sub_pos.exact_decimal.as_str().len(), 1076);
    assert_decimal_matches_dyadic(
        min_sub_pos.exact_decimal.as_str(),
        Dyadic {
            neg: false,
            sig: 1,
            exp2: -1074,
        },
    );

    let min_sub_neg = decode_scalar(ScalarFormat::Fp64, (1u64 << 63) | 1);
    assert_eq!(min_sub_neg.exact_decimal.as_str().len(), 1077);
    assert_decimal_matches_dyadic(
        min_sub_neg.exact_decimal.as_str(),
        Dyadic {
            neg: true,
            sig: 1,
            exp2: -1074,
        },
    );

    // FP64 MAX: 309 integer digits
    let f64_max = decode_scalar(ScalarFormat::Fp64, f64::MAX.to_bits());
    assert_eq!(f64_max.exact_decimal.as_str().len(), 309);
    assert_decimal_matches_dyadic(
        f64_max.exact_decimal.as_str(),
        Dyadic::from_f64(f64::MAX).unwrap(),
    );

    // FP32 smallest subnormal: 2^-149 = 151 chars exact
    let f32_min = decode_scalar(ScalarFormat::Fp32, 1);
    assert_eq!(f32_min.exact_decimal.as_str().len(), 151);
    assert_decimal_matches_dyadic(
        f32_min.exact_decimal.as_str(),
        Dyadic {
            neg: false,
            sig: 1,
            exp2: -149,
        },
    );

    // 0.1 + 0.2 exact FP64 decimal
    let sum = 0.1_f64 + 0.2_f64;
    let dec_sum = decode_scalar(ScalarFormat::Fp64, sum.to_bits());
    assert_eq!(
        dec_sum.exact_decimal.as_str(),
        "0.3000000000000000444089209850062616169452667236328125"
    );

    // All 5 rounding modes on exact midpoint 1.5 -> E4M3 & FP16; E4M3 saturation @ 448 vs NaN @ 464+eps
    let mid_464 = Dyadic::from_f64(464.0).unwrap();
    assert_eq!(
        encode_scalar_dyadic(
            ScalarFormat::OcpE4M3,
            mid_464,
            EncodeOpts::new(RoundMode::TiesToEven)
        ),
        0x7E
    );
    assert_eq!(
        encode_scalar_dyadic(
            ScalarFormat::OcpE4M3,
            mid_464,
            EncodeOpts::new(RoundMode::TiesAwayFromZero)
        ),
        0x7F
    );
    assert_eq!(
        encode_scalar_dyadic(
            ScalarFormat::OcpE4M3,
            mid_464,
            EncodeOpts {
                round_mode: RoundMode::TiesAwayFromZero,
                ftz: false,
                saturate: true
            }
        ),
        0x7E
    );
    assert_eq!(
        encode_scalar_f64(
            ScalarFormat::OcpE4M3,
            500.0,
            EncodeOpts::new(RoundMode::TowardZero)
        ),
        0x7E
    );
    assert_eq!(
        encode_scalar_f64(
            ScalarFormat::OcpE4M3,
            500.0,
            EncodeOpts::new(RoundMode::TowardNegInf)
        ),
        0x7E
    );
    assert_eq!(
        encode_scalar_f64(
            ScalarFormat::OcpE4M3,
            500.0,
            EncodeOpts::new(RoundMode::TowardPosInf)
        ),
        0x7F
    );
    assert_eq!(
        encode_scalar_f64(
            ScalarFormat::OcpE4M3,
            -500.0,
            EncodeOpts::new(RoundMode::TowardPosInf)
        ),
        0xFE
    );

    // MXFP4 E8M0 = 0xFF => NaN for ALL 16 E2M1 elements (OCP MX v1.0 §5.4.1)
    for e2m1 in 0u64..16 {
        let bits = (0xFFu64 << 4) | e2m1;
        let dec = decode_scalar(ScalarFormat::OcpMxFp4, bits);
        assert_eq!(
            dec.category,
            ValueClass::NaN {
                quiet: true,
                payload: 0
            }
        );
    }
    // Posit16 geometric-mean tie at 2^27 (even 0x7FFE) and 2^-27 (odd 0x0001 -> 0x0002)
    assert_eq!(
        encode_scalar_f64(
            ScalarFormat::Posit16Es1,
            (1u64 << 27) as f64,
            EncodeOpts::new(RoundMode::TiesToEven)
        ),
        0x7FFE
    );
    assert_eq!(
        encode_scalar_dyadic(
            ScalarFormat::Posit16Es1,
            Dyadic {
                neg: false,
                sig: 1,
                exp2: -27
            },
            EncodeOpts::new(RoundMode::TiesToEven)
        ),
        0x0002
    );
    assert_eq!(
        encode_scalar_dyadic(
            ScalarFormat::Posit16Es1,
            Dyadic {
                neg: false,
                sig: 1,
                exp2: -27
            },
            EncodeOpts::new(RoundMode::TowardZero)
        ),
        0x0001
    );
    assert_eq!(
        encode_scalar_dyadic(
            ScalarFormat::Posit16Es1,
            Dyadic {
                neg: true,
                sig: 1,
                exp2: -27
            },
            EncodeOpts::new(RoundMode::TowardNegInf)
        ),
        0xFFFE
    );
    assert_eq!(
        encode_scalar_dyadic(
            ScalarFormat::Posit16Es1,
            Dyadic {
                neg: true,
                sig: 1,
                exp2: -27
            },
            EncodeOpts::new(RoundMode::TowardPosInf)
        ),
        0xFFFF
    );

    // Exhaustive 4,096-state scalar OcpMxFp4 check (all 256 E8M0 scales x 16 E2M1 elements)
    let e2m1_vals: [f64; 16] = [
        0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, -0.0, -0.5, -1.0, -1.5, -2.0, -3.0, -4.0, -6.0,
    ];
    for scale in 0u64..256 {
        for elem in 0u64..16 {
            let bits = (scale << 4) | elem;
            let (cls, d) = decode_scalar_dyadic(ScalarFormat::OcpMxFp4, bits);
            if scale == 0xFF {
                assert_eq!(
                    cls,
                    ValueClass::NaN {
                        quiet: true,
                        payload: 0
                    }
                );
                assert!(d.is_none());
            } else {
                let expected = e2m1_vals[elem as usize] * 2.0_f64.powi((scale as i32) - 127);
                let got = d.expect("finite mxfp4").to_f64();
                assert_eq!(
                    got.to_bits(),
                    expected.to_bits(),
                    "mxfp4 mismatch scale=0x{scale:02x} elem={elem}"
                );
            }
        }
    }

    // FTZ test on FP16 subnormal 2^-24
    let sub_fp16 = Dyadic {
        neg: false,
        sig: 1,
        exp2: -24,
    };
    assert_eq!(
        encode_scalar_dyadic(
            ScalarFormat::Fp16,
            sub_fp16,
            EncodeOpts {
                round_mode: RoundMode::TiesToEven,
                ftz: false,
                saturate: false,
            }
        ),
        0x0001
    );
    assert_eq!(
        encode_scalar_dyadic(
            ScalarFormat::Fp16,
            sub_fp16,
            EncodeOpts {
                round_mode: RoundMode::TiesToEven,
                ftz: true,
                saturate: false,
            }
        ),
        0x0000
    );
}
