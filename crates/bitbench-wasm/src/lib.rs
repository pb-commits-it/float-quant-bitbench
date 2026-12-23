#![cfg_attr(all(target_arch = "wasm32", not(test)), no_std)]

//! Zero-allocator `wasm32-unknown-unknown` C-ABI exports for `float-quant-bitbench`.

mod json;
mod serialize;

use core::cell::UnsafeCell;

use bitbench_core::{
    decode_scalar, encode_scalar_f64, BlockQ4K, EncodeOpts, MxFp4Block, RoundMode, ScalarFormat,
};

use crate::json::JsonWriter;

const IN_CAP: usize = 4096;
const OUT_CAP: usize = 65536;

const ERR_INVALID_FORMAT: i32 = -1;
const ERR_INVALID_ROUND_MODE: i32 = -2;
const ERR_INVALID_INPUT: i32 = -3;
const ERR_OUT_OVERFLOW: i32 = -4;

struct StaticBuf<const N: usize>(UnsafeCell<[u8; N]>);

// SAFETY: `bitbench-wasm` targets single-threaded `wasm32-unknown-unknown` without atomics,
// and every exported C-ABI entry point runs to completion without re-entrancy.
unsafe impl<const N: usize> Sync for StaticBuf<N> {}

static IN_BUF: StaticBuf<IN_CAP> = StaticBuf(UnsafeCell::new([0u8; IN_CAP]));
static OUT_BUF: StaticBuf<OUT_CAP> = StaticBuf(UnsafeCell::new([0u8; OUT_CAP]));

#[cfg(all(target_arch = "wasm32", not(test)))]
#[panic_handler]
fn panic_handler(_info: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}

fn parse_format(id: u32) -> Option<ScalarFormat> {
    match id {
        0 => Some(ScalarFormat::Fp64),
        1 => Some(ScalarFormat::Fp32),
        2 => Some(ScalarFormat::Fp16),
        3 => Some(ScalarFormat::Bf16),
        4 => Some(ScalarFormat::OcpE4M3),
        5 => Some(ScalarFormat::OcpE5M2),
        6 => Some(ScalarFormat::OcpMxFp4),
        7 => Some(ScalarFormat::Posit16Es1),
        _ => None,
    }
}

fn parse_round_mode(id: u32) -> Option<RoundMode> {
    match id {
        0 => Some(RoundMode::TiesToEven),
        1 => Some(RoundMode::TowardZero),
        2 => Some(RoundMode::TowardNegInf),
        3 => Some(RoundMode::TowardPosInf),
        4 => Some(RoundMode::TiesAwayFromZero),
        _ => None,
    }
}

fn with_out_json<F: FnOnce(&mut JsonWriter<'_>)>(f: F) -> i32 {
    // SAFETY: Single-threaded non-reentrant WASM entry point; mutable borrow ends before return.
    let out = unsafe { &mut *OUT_BUF.0.get() };
    let mut writer = JsonWriter::new(out);
    f(&mut writer);
    match writer.finish() {
        Some(len) if len <= i32::MAX as usize => len as i32,
        _ => ERR_OUT_OVERFLOW,
    }
}

/// Returns the ABI version (`1`).
#[no_mangle]
pub extern "C" fn bitbench_abi_version() -> u32 {
    1
}

/// Returns pointer to the static input scratch buffer (`4096` bytes).
#[no_mangle]
pub extern "C" fn bitbench_in_buf_ptr() -> *mut u8 {
    IN_BUF.0.get().cast::<u8>()
}

/// Returns byte capacity of the static input scratch buffer.
#[no_mangle]
pub extern "C" fn bitbench_in_buf_cap() -> u32 {
    IN_CAP as u32
}

/// Returns pointer to the static UTF-8 JSON output buffer (`65536` bytes).
#[no_mangle]
pub extern "C" fn bitbench_out_buf_ptr() -> *const u8 {
    OUT_BUF.0.get().cast::<u8>()
}

/// Returns byte capacity of the static output buffer.
#[no_mangle]
pub extern "C" fn bitbench_out_buf_cap() -> u32 {
    OUT_CAP as u32
}

/// Decodes scalar `(bits_lo | (bits_hi << 32))` for `fmt_id` (`0..=7`) into JSON in `OUT_BUF`.
#[no_mangle]
pub extern "C" fn bitbench_decode_scalar(fmt_id: u32, bits_lo: u32, bits_hi: u32) -> i32 {
    let Some(fmt) = parse_format(fmt_id) else {
        return ERR_INVALID_FORMAT;
    };
    let raw_bits = u64::from(bits_lo) | (u64::from(bits_hi) << 32);
    let dec = decode_scalar(fmt, raw_bits);
    with_out_json(|w| serialize::write_decoded_scalar(w, fmt, &dec))
}

/// Encodes `val` under `fmt_id`, `rm_id`, and `flags` (`bit 0 = ftz`, `bit 1 = saturate`).
#[no_mangle]
pub extern "C" fn bitbench_encode_scalar(fmt_id: u32, val: f64, rm_id: u32, flags: u32) -> i32 {
    let Some(fmt) = parse_format(fmt_id) else {
        return ERR_INVALID_FORMAT;
    };
    let Some(rm) = parse_round_mode(rm_id) else {
        return ERR_INVALID_ROUND_MODE;
    };
    let opts = EncodeOpts {
        round_mode: rm,
        ftz: (flags & 1) != 0,
        saturate: (flags & 2) != 0,
    };
    let bits = encode_scalar_f64(fmt, val, opts);
    let dec = decode_scalar(fmt, bits);
    with_out_json(|w| serialize::write_decoded_scalar(w, fmt, &dec))
}

/// Inspects a 17-byte OCP `MXFP4` block staged in `IN_BUF[..17]`.
#[no_mangle]
pub extern "C" fn bitbench_mxfp4_block_inspect(in_len: u32) -> i32 {
    if in_len != 17 {
        return ERR_INVALID_INPUT;
    }
    let mut raw = [0u8; 17];
    // SAFETY: Single-threaded non-reentrant WASM entry point; `17 <= IN_CAP`.
    unsafe {
        let src = &*IN_BUF.0.get();
        raw.copy_from_slice(&src[..17]);
    }
    let blk = MxFp4Block::from_bytes(&raw);
    with_out_json(|w| serialize::write_mxfp4_block(w, &blk))
}

/// Inspects a 144-byte GGUF `BlockQ4K` staged in `IN_BUF[..144]`.
#[no_mangle]
pub extern "C" fn bitbench_q4k_inspect(in_len: u32) -> i32 {
    if in_len != 144 {
        return ERR_INVALID_INPUT;
    }
    let mut raw = [0u8; 144];
    // SAFETY: Single-threaded non-reentrant WASM entry point; `144 <= IN_CAP`.
    unsafe {
        let src = &*IN_BUF.0.get();
        raw.copy_from_slice(&src[..144]);
    }
    let blk = BlockQ4K::from_bytes(&raw);
    with_out_json(|w| serialize::write_q4k_block(w, &blk))
}

/// Quantizes deterministic 256 weights with an outlier into `BlockQ4K` and stages bytes in `IN_BUF`.
#[no_mangle]
pub extern "C" fn bitbench_q4k_outlier_demo(outlier_mag: f32, outlier_idx: u32) -> i32 {
    if !outlier_mag.is_finite() || outlier_idx >= 256 {
        return ERR_INVALID_INPUT;
    }
    let mut raw = [0u8; 144];
    let rc = with_out_json(|w| {
        serialize::write_q4k_outlier_demo(w, outlier_mag, outlier_idx as usize, &mut raw)
    });
    if rc > 0 {
        // SAFETY: Single-threaded non-reentrant WASM entry point; `144 <= IN_CAP`.
        unsafe {
            let dst = &mut *IN_BUF.0.get();
            dst[..144].copy_from_slice(&raw);
        }
    }
    rc
}

/// Runs classic `[big, small * small_count, -big]` swamping trace (`small_count <= 254`).
#[no_mangle]
pub extern "C" fn bitbench_swamping_classic(
    fmt_id: u32,
    big: f64,
    small: f64,
    small_count: u32,
) -> i32 {
    let Some(fmt) = parse_format(fmt_id) else {
        return ERR_INVALID_FORMAT;
    };
    if small_count > 254 || !big.is_finite() || !small.is_finite() {
        return ERR_INVALID_INPUT;
    }
    with_out_json(|w| serialize::write_swamping_classic(w, fmt, big, small, small_count as usize))
}

/// Runs 256-way `FP8` (`OcpE4M3` = `4` or `OcpE5M2` = `5`) dot-product drift benchmark.
#[no_mangle]
pub extern "C" fn bitbench_fp8_dot256(fmt_id: u32, seed: u32) -> i32 {
    let Some(fmt) = parse_format(fmt_id) else {
        return ERR_INVALID_FORMAT;
    };
    if fmt != ScalarFormat::OcpE4M3 && fmt != ScalarFormat::OcpE5M2 {
        return ERR_INVALID_FORMAT;
    }
    with_out_json(|w| serialize::write_fp8_dot256(w, fmt, seed))
}
