use bitbench_core::{Dyadic, ExactDecimal};

/// Bounded `#![no_std]` RFC 8259 JSON writer over a fixed caller slice.
pub struct JsonWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
    overflow: bool,
}

impl<'a> JsonWriter<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            pos: 0,
            overflow: false,
        }
    }

    pub fn finish(self) -> Option<usize> {
        if self.overflow {
            None
        } else {
            Some(self.pos)
        }
    }

    pub fn raw(&mut self, s: &str) {
        self.raw_bytes(s.as_bytes());
    }

    pub fn byte(&mut self, b: u8) {
        if self.pos < self.buf.len() {
            self.buf[self.pos] = b;
            self.pos += 1;
        } else {
            self.overflow = true;
        }
    }

    fn raw_bytes(&mut self, bs: &[u8]) {
        let end = self.pos.saturating_add(bs.len());
        if end <= self.buf.len() {
            self.buf[self.pos..end].copy_from_slice(bs);
            self.pos = end;
        } else {
            self.overflow = true;
        }
    }

    pub fn key(&mut self, name: &str, comma: bool) {
        if comma {
            self.byte(b',');
        }
        self.string(name);
        self.byte(b':');
    }

    pub fn string(&mut self, s: &str) {
        self.byte(b'"');
        for b in s.bytes() {
            match b {
                b'"' => self.raw("\\\""),
                b'\\' => self.raw("\\\\"),
                b'\n' => self.raw("\\n"),
                b'\r' => self.raw("\\r"),
                b'\t' => self.raw("\\t"),
                0x00..=0x1F => {
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    self.raw("\\u00");
                    self.byte(HEX[(b >> 4) as usize]);
                    self.byte(HEX[(b & 0xF) as usize]);
                }
                _ => self.byte(b),
            }
        }
        self.byte(b'"');
    }

    pub fn bool_val(&mut self, v: bool) {
        self.raw(if v { "true" } else { "false" });
    }

    pub fn u64_val(&mut self, mut v: u64) {
        if v == 0 {
            self.byte(b'0');
            return;
        }
        let mut tmp = [0u8; 20];
        let mut n = 0usize;
        while v > 0 {
            tmp[n] = b'0' + (v % 10) as u8;
            v /= 10;
            n += 1;
        }
        for i in (0..n).rev() {
            self.byte(tmp[i]);
        }
    }

    pub fn i64_val(&mut self, v: i64) {
        if v < 0 {
            self.byte(b'-');
            self.u64_val(v.unsigned_abs());
        } else {
            self.u64_val(v as u64);
        }
    }

    pub fn hex_u64_str(&mut self, v: u64, width_bits: u8) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let nibbles = usize::from(width_bits.div_ceil(4)).max(1);
        self.raw("\"0x");
        for i in (0..nibbles).rev() {
            let nib = ((v >> (i * 4)) & 0xF) as usize;
            self.byte(HEX[nib]);
        }
        self.byte(b'"');
    }

    pub fn hex_bytes_str(&mut self, bytes: &[u8]) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        self.byte(b'"');
        for &b in bytes {
            self.byte(HEX[(b >> 4) as usize]);
            self.byte(HEX[(b & 0xF) as usize]);
        }
        self.byte(b'"');
    }

    /// Formats a finite `f64` as a valid JSON number (up to 17 significant digits), or `null`.
    pub fn f64_val(&mut self, v: f64) {
        if !v.is_finite() {
            self.raw("null");
            return;
        }
        if v == 0.0 {
            self.byte(b'0');
            return;
        }
        let Some(dy) = Dyadic::from_f64(v) else {
            self.raw("null");
            return;
        };
        let dec = ExactDecimal::from_dyadic(dy);
        let s = dec.as_str();
        if s.len() <= 20 {
            self.raw(s);
            return;
        }
        let bytes = s.as_bytes();
        let mut idx = 0usize;
        if bytes[0] == b'-' {
            self.byte(b'-');
            idx = 1;
        }
        let body = &bytes[idx..];
        let dot_pos = body.iter().position(|&c| c == b'.').unwrap_or(body.len());
        let mut sig = [0u8; 17];
        let mut slen = 0usize;
        let mut first_nz_pos: Option<usize> = None;
        let mut round_up = false;
        let mut dpos = 0usize;
        for &c in body {
            if c == b'.' {
                continue;
            }
            if first_nz_pos.is_none() {
                if c != b'0' {
                    first_nz_pos = Some(dpos);
                    sig[0] = c - b'0';
                    slen = 1;
                }
            } else if slen < 17 {
                sig[slen] = c - b'0';
                slen += 1;
            } else {
                round_up = c >= b'5';
                break;
            }
            dpos += 1;
        }
        let Some(fnz) = first_nz_pos else {
            self.byte(b'0');
            return;
        };
        let mut exp10 = (dot_pos as i64) - (fnz as i64) - 1;
        if round_up {
            let mut carry = 1u8;
            for d in sig[..slen].iter_mut().rev() {
                let sum = *d + carry;
                if sum >= 10 {
                    *d = sum - 10;
                    carry = 1;
                } else {
                    *d = sum;
                    carry = 0;
                    break;
                }
            }
            if carry > 0 {
                sig[0] = 1;
                slen = 1;
                exp10 += 1;
            }
        }
        while slen > 1 && sig[slen - 1] == 0 {
            slen -= 1;
        }
        self.byte(b'0' + sig[0]);
        if slen > 1 {
            self.byte(b'.');
            for &d in &sig[1..slen] {
                self.byte(b'0' + d);
            }
        }
        self.byte(b'e');
        self.i64_val(exp10);
    }
}
