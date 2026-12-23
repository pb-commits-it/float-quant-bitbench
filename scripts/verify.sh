#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT}"

export PATH="${ROOT}/.toolchain/bin:${HOME}/.cargo/bin:${PATH}"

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

echo "==> Check wasm32-unknown-unknown target compilation (${CARGO_TC:-default})"
cargo ${CARGO_TC} build -p bitbench-wasm --target wasm32-unknown-unknown --locked --release

echo "==> Security scanners (gitleaks + cargo-audit)"
"${ROOT}/scripts/install_toolchain.sh" security
gitleaks dir --redact --exit-code 1 --no-banner .
gitleaks git --redact --exit-code 1 --no-banner .
cargo-audit audit

echo "verify.sh: ALL CHECKS PASSED"
