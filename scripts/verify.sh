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

echo "==> Headless Node.js WASM verification & independent Python oracle"
node "${ROOT}/tools/test_wasm_headless.mjs" "${ROOT}/dist/bitbench.wasm"
node "${ROOT}/tools/capture_wasm_oracle.mjs" "${ROOT}/dist/bitbench.wasm" "${ROOT}/dist/wasm-oracle-capture.json"
python3 "${ROOT}/tools/verify_ui_oracle.py" "${ROOT}/dist/wasm-oracle-capture.json"

echo "==> Build offline web instrument, URL-state tests, and Atlas SVG plates"
if [ ! -d "${ROOT}/web/node_modules/esbuild" ]; then
  npm ci --include=dev --prefix "${ROOT}/web"
fi
npm run build --prefix "${ROOT}/web"
node --test "${ROOT}/web/test/url_state.test.mjs"
node "${ROOT}/tools/generate_plates.mjs"

echo "==> 12-state headless Chrome CDP, axe-core, Python DOM oracle, and SVG headroom check"
flock /tmp/float-quant-bitbench-chrome.lock node "${ROOT}/web/tools/verify_ui_cdp.mjs" "${ROOT}/web/dist"

echo "==> Security scanners (gitleaks + cargo-audit + npm audit)"
"${ROOT}/scripts/install_toolchain.sh" security
gitleaks dir --redact --exit-code 1 --no-banner .
gitleaks git --redact --exit-code 1 --no-banner .
cargo-audit audit
npm audit --prefix "${ROOT}/web" --audit-level=high

echo "verify.sh: ALL CHECKS PASSED"
