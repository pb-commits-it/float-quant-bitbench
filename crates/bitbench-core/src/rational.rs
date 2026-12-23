use core::cmp::Ordering;
use core::fmt;

/// IEEE 754 and Posit rounding modes supported by the scalar encoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundMode {
    TiesToEven,
    TowardZero,
    TowardNegInf,
    TowardPosInf,
    TiesAwayFromZero,
}

/// Encoding flags controlling rounding, flush-to-zero, and saturation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodeOpts {
    pub round_mode: RoundMode,
    pub ftz: bool,
    pub saturate: bool,
}

impl EncodeOpts {
    pub const fn new(round_mode: RoundMode) -> Self {
        Self {
            round_mode,
            ftz: false,
            saturate: false,
        }
    }
}

/// Exact dyadic rational `(-1)^neg * sig * 2^exp2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dyadic {
    pub neg: bool,
    pub sig: u128,
    pub exp2: i32,
}

impl Dyadic {
    pub const fn zero(neg: bool) -> Self {
        Self {
            neg,
            sig: 0,
            exp2: 0,
        }
    }

    /// Converts a finite `f64` into its exact dyadic rational; returns `None` for Inf/NaN.
    pub fn from_f64(v: f64) -> Option<Self> {
        let bits = v.to_bits();
        let neg = (bits >> 63) != 0;
        let exp = ((bits >> 52) & 0x7FF) as i32;
        let frac = bits & ((1u64 << 52) - 1);
        if exp == 0x7FF {
            None
        } else if exp == 0 {
            if frac == 0 {
                Some(Self::zero(neg))
            } else {
                Some(Self {
                    neg,
                    sig: frac as u128,
                    exp2: -1074,
                })
            }
        } else {
            Some(Self {
                neg,
                sig: ((1u64 << 52) | frac) as u128,
                exp2: exp - 1075,
            })
        }
    }

    /// Exact numerical comparison (`-0 == +0`).
    pub fn cmp_exact(self, other: Self) -> Ordering {
        if self.sig == 0 && other.sig == 0 {
            return Ordering::Equal;
        }
        if self.sig == 0 {
            return if other.neg {
                Ordering::Greater
            } else {
                Ordering::Less
            };
        }
        if other.sig == 0 {
            return if self.neg {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        if self.neg != other.neg {
            return if self.neg {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let a_lz = self.sig.leading_zeros();
        let b_lz = other.sig.leading_zeros();
        let a_msb = self.exp2.saturating_add(127 - a_lz as i32);
        let b_msb = other.exp2.saturating_add(127 - b_lz as i32);
        let mag_ord = match a_msb.cmp(&b_msb) {
            Ordering::Equal => (self.sig << a_lz).cmp(&(other.sig << b_lz)),
            ord => ord,
        };
        if self.neg {
            mag_ord.reverse()
        } else {
            mag_ord
        }
    }

    /// Rounds this dyadic rational to `f64` using TiesToEven.
    pub fn to_f64(self) -> f64 {
        let bits = crate::ieee::encode_ieee(
            crate::ieee::FP64_SPEC,
            self,
            EncodeOpts::new(RoundMode::TiesToEven),
        );
        f64::from_bits(bits)
    }
}

/// Decides whether to increment `base` given `(neg, lsb_odd, guard, sticky, rm)`.
pub const fn should_round_up(
    neg: bool,
    lsb_odd: bool,
    guard: bool,
    sticky: bool,
    rm: RoundMode,
) -> bool {
    let any_rem = guard || sticky;
    match rm {
        RoundMode::TiesToEven => guard && (sticky || lsb_odd),
        RoundMode::TiesAwayFromZero => guard,
        RoundMode::TowardZero => false,
        RoundMode::TowardPosInf => !neg && any_rem,
        RoundMode::TowardNegInf => neg && any_rem,
    }
}

/// Exact right-shift of `sig` by `shift` bits under `RoundMode`.
pub fn round_shift_right(neg: bool, sig: u128, shift: u32, rm: RoundMode) -> u128 {
    if shift == 0 || sig == 0 {
        return sig;
    }
    let (base, guard, sticky) = match shift.cmp(&128) {
        Ordering::Less => {
            let base = sig >> shift;
            let half = 1u128 << (shift - 1);
            let mask = (1u128 << shift) - 1;
            let rem = sig & mask;
            (base, rem >= half, (rem & (half - 1)) != 0)
        }
        Ordering::Equal => {
            let half = 1u128 << 127;
            (0, sig >= half, (sig & (half - 1)) != 0)
        }
        Ordering::Greater => (0, false, true),
    };
    let inc = should_round_up(neg, (base & 1) != 0, guard, sticky, rm);
    base + u128::from(inc)
}

/// Fixed-capacity `#![no_std]` buffer holding exact dyadic expansions up to `2^-1074` (`1,077` bytes).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExactDecimal {
    buf: [u8; 1152],
    len: u16,
}

impl ExactDecimal {
    pub const CAPACITY: usize = 1152;

    pub const fn empty() -> Self {
        Self {
            buf: [0u8; 1152],
            len: 0,
        }
    }

    pub fn from_ascii(s: &str) -> Self {
        let mut out = Self::empty();
        out.push_bytes(s.as_bytes());
        out
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len as usize]).unwrap_or("")
    }

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn push_byte(&mut self, b: u8) {
        let idx = self.len as usize;
        if idx < Self::CAPACITY {
            self.buf[idx] = b;
            self.len += 1;
        }
    }

    fn push_bytes(&mut self, bs: &[u8]) {
        for &b in bs {
            self.push_byte(b);
        }
    }

    /// Formats a finite `Dyadic` exactly in base 10 via fixed-width base-10^9 limbs.
    pub fn from_dyadic(d: Dyadic) -> Self {
        if d.sig == 0 {
            return Self::from_ascii(if d.neg { "-0" } else { "0" });
        }
        let tz = d.sig.trailing_zeros();
        let m = d.sig >> tz;
        let e = d.exp2.saturating_add(tz as i32);
        if !(-1074..=1024).contains(&e) {
            return Self::from_ascii("out-of-range");
        }
        let mut digits = [0u8; 864];
        let d_len = if e >= 0 {
            expand_mul_pow(m, 2, e as u32, &mut digits)
        } else {
            expand_mul_pow(m, 5, (-e) as u32, &mut digits)
        };
        let mut out = Self::empty();
        if d.neg {
            out.push_byte(b'-');
        }
        if e >= 0 {
            out.push_bytes(&digits[..d_len]);
        } else {
            let k = (-e) as usize;
            if d_len <= k {
                out.push_bytes(b"0.");
                for _ in 0..(k - d_len) {
                    out.push_byte(b'0');
                }
                out.push_bytes(&digits[..d_len]);
            } else {
                let split = d_len - k;
                out.push_bytes(&digits[..split]);
                out.push_byte(b'.');
                out.push_bytes(&digits[split..d_len]);
            }
        }
        out
    }
}

fn expand_mul_pow(mut m: u128, base: u64, mut pow: u32, out: &mut [u8; 864]) -> usize {
    const LIMB_BASE: u64 = 1_000_000_000;
    let mut limbs = [0u32; 96];
    let mut n = 0usize;
    while m > 0 && n < limbs.len() {
        limbs[n] = (m % u128::from(LIMB_BASE)) as u32;
        m /= u128::from(LIMB_BASE);
        n += 1;
    }
    let chunk_max: u32 = if base == 2 { 29 } else { 13 };
    while pow > 0 {
        let step = pow.min(chunk_max);
        let mult = base.pow(step);
        let mut carry = 0u64;
        for limb in limbs.iter_mut().take(n) {
            let acc = u64::from(*limb) * mult + carry;
            *limb = (acc % LIMB_BASE) as u32;
            carry = acc / LIMB_BASE;
        }
        while carry > 0 && n < limbs.len() {
            limbs[n] = (carry % LIMB_BASE) as u32;
            carry /= LIMB_BASE;
            n += 1;
        }
        pow -= step;
    }
    let mut pos = 0usize;
    if n == 0 {
        out[0] = b'0';
        return 1;
    }
    // Format most-significant limb without leading zeros.
    let mut top = limbs[n - 1];
    let mut tmp = [0u8; 10];
    let mut tlen = 0usize;
    if top == 0 {
        tmp[0] = b'0';
        tlen = 1;
    } else {
        while top > 0 {
            tmp[tlen] = b'0' + (top % 10) as u8;
            top /= 10;
            tlen += 1;
        }
    }
    for i in (0..tlen).rev() {
        out[pos] = tmp[i];
        pos += 1;
    }
    for idx in (0..(n - 1)).rev() {
        let mut v = limbs[idx];
        let mut blk = [b'0'; 9];
        for b in blk.iter_mut().rev() {
            *b = b'0' + (v % 10) as u8;
            v /= 10;
        }
        out[pos..pos + 9].copy_from_slice(&blk);
        pos += 9;
    }
    pos
}

impl fmt::Display for ExactDecimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for ExactDecimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
