#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT}"

export PATH="${ROOT}/.toolchain/bin:${HOME}/.cargo/bin:${HOME}/.local/bin:${PATH}"

CARGO_TC=""
if command -v rustup >/dev/null 2>&1 && rustup toolchain list | grep -q '^1\.85\.0'; then
  CARGO_TC="+1.85.0"
fi

echo "==> Rust format check (${CARGO_TC:-default})"
cargo ${CARGO_TC} fmt --all -- --check

echo "==> Rust clippy (${CARGO_TC:-default})"
cargo ${CARGO_TC} clippy --workspace --all-targets --locked -- -D warnings

echo "==> Rust workspace tests (${CARGO_TC:-default})"
cargo ${CARGO_TC} test --workspace --locked --release

echo "==> Build standalone WASM binary (<90 KiB)"
"${ROOT}/scripts/install_toolchain.sh" wasm
"${ROOT}/scripts/build_wasm.sh"

echo "==> Headless Node.js WASM verification"
node "${ROOT}/tools/test_wasm_headless.mjs" "${ROOT}/dist/bitbench.wasm"

echo "==> Security scanners (gitleaks + cargo-audit)"
"${ROOT}/scripts/install_toolchain.sh" security
gitleaks dir --redact --exit-code 1 --no-banner .
gitleaks git --redact --exit-code 1 --no-banner .
cargo-audit audit

echo "verify.sh: ALL CHECKS PASSED"
