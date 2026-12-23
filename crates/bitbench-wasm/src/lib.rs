#![cfg_attr(all(target_arch = "wasm32", not(test)), no_std)]

//! Zero-allocator WASM exports for `float-quant-bitbench`.

#[cfg(all(target_arch = "wasm32", not(test)))]
#[panic_handler]
fn panic_handler(_info: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}

/// Returns the active ABI version for the scaffold.
#[no_mangle]
pub extern "C" fn bitbench_abi_version() -> u32 {
    1
}
