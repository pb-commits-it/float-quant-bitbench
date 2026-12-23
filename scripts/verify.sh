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

echo "==> Headless Node.js WASM verification, reproducible CPU bench, & independent Python oracle"
node "${ROOT}/tools/test_wasm_headless.mjs" "${ROOT}/dist/bitbench.wasm"
node "${ROOT}/tools/bench_wasm.mjs" "${ROOT}/dist/bitbench.wasm" "${ROOT}/dist/bench.json"
node "${ROOT}/tools/capture_wasm_oracle.mjs" "${ROOT}/dist/bitbench.wasm" "${ROOT}/dist/wasm-oracle-capture.json"
python3 -I "${ROOT}/tools/verify_ui_oracle.py" "${ROOT}/dist/wasm-oracle-capture.json"

echo "==> Build offline web instrument, URL-state tests, and verify committed Atlas SVG plates"
npm ci --include=dev --prefix "${ROOT}/web"
npm run build --prefix "${ROOT}/web"
node --test "${ROOT}/web/test/url_state.test.mjs"
node "${ROOT}/tools/generate_plates.mjs"
git diff --exit-code -- assets/

echo "==> 24-state (Scalar + Block) headless Chrome CDP, axe-core, Log/CSP, Python DOM oracle, & SVG headroom"
flock /tmp/float-quant-bitbench-chrome.lock node "${ROOT}/web/tools/verify_ui_cdp.mjs" "${ROOT}/web/dist"

echo "==> Security scanners (gitleaks + cargo-audit + npm audit)"
"${ROOT}/scripts/install_toolchain.sh" security
gitleaks dir --redact --exit-code 1 --no-banner .
gitleaks git --redact --exit-code 1 --no-banner .
cargo-audit audit
npm audit --prefix "${ROOT}/web" --audit-level=high

echo "verify.sh: ALL CHECKS PASSED"
