#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT}"

export PATH="${ROOT}/.toolchain/bin:${HOME}/.cargo/bin:${PATH}"

CARGO_TC=""
if command -v rustup >/dev/null 2>&1 && rustup toolchain list | grep -q '^1\.85\.0'; then
  CARGO_TC="+1.85.0"
fi

RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=--max-memory=4194304" \
  cargo ${CARGO_TC} build -p bitbench-wasm --target wasm32-unknown-unknown --locked --release

RAW_WASM="${ROOT}/target/wasm32-unknown-unknown/release/bitbench_wasm.wasm"
mkdir -p "${ROOT}/dist"
OUT_WASM="${ROOT}/dist/bitbench.wasm"

RAW_BYTES="$(wc -c < "${RAW_WASM}")"

if [ -x "${ROOT}/.toolchain/binaryen/bin/wasm-opt" ]; then
  "${ROOT}/.toolchain/binaryen/bin/wasm-opt" -Oz "${RAW_WASM}" -o "${OUT_WASM}"
else
  cp "${RAW_WASM}" "${OUT_WASM}"
fi

OPT_BYTES="$(wc -c < "${OUT_WASM}")"
echo "build_wasm: raw=${RAW_BYTES} B, final=${OPT_BYTES} B (budget < 92160 B)"
if [ "${OPT_BYTES}" -ge 92160 ]; then
  echo "ERROR: WASM binary ${OPT_BYTES} B exceeds 90 KiB budget" >&2
  exit 1
fi
