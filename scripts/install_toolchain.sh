#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TC="${ROOT}/.toolchain"
BIN_DIR="${TC}/bin"
mkdir -p "${BIN_DIR}"

MODE="${1:-security}"

GITLEAKS_SHA="551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb"
GITLEAKS_BIN_SHA="88f91962aa2f93ac6ab281d553b9e125f5197bbbce38f9f2437f7299c32e5509"
CARGO_AUDIT_SHA="4f01c74ed84b2dffd0b1d37012a62cdf2a92c96e25bdf8eec7fcc0d4d3eb7811"
CARGO_AUDIT_BIN_SHA="ae133cc7bdfc6d61d1f9d000da3259423f1a232e6275e9ade45b4b4c67207b64"
BINARYEN_SHA="e959f2170af4c20c552e9de3a0253704d6a9d2766e8fdb88e4d6ac4bae9388fe"
WASM_OPT_SHA="d66c6724c07334155720eb2def29c434dcaaf741ce859b4f7f389e22674f9c4a"

CLEANUP_DIRS=()
MK_TMP=""
cleanup() {
  for d in "${CLEANUP_DIRS[@]:-}"; do
    if [ -n "${d}" ] && [ -d "${d}" ]; then
      rm -rf "${d}"
    fi
  done
}
trap cleanup EXIT

make_tmp() {
  MK_TMP="$(mktemp -d)"
  CLEANUP_DIRS+=("${MK_TMP}")
}

download_verified() {
  local url="$1"
  local expected_sha="$2"
  local dest="$3"
  curl -fsSL --retry 3 --retry-delay 2 -o "${dest}" "${url}"
  printf '%s  %s\n' "${expected_sha}" "${dest}" | sha256sum --strict -c - >/dev/null
}

bin_hash_matches() {
  local path="$1"
  local expected_sha="$2"
  [ -x "${path}" ] && printf '%s  %s\n' "${expected_sha}" "${path}" | sha256sum --strict -c - >/dev/null 2>&1
}

stamp_matches() {
  local stamp="$1"
  local expected="$2"
  [ -f "${stamp}" ] && [ "$(cat "${stamp}")" = "${expected}" ]
}

install_gitleaks() {
  local bin="${BIN_DIR}/gitleaks"
  if bin_hash_matches "${bin}" "${GITLEAKS_BIN_SHA}"; then
    return 0
  fi
  make_tmp
  local tmp="${MK_TMP}"
  download_verified \
    "https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_linux_x64.tar.gz" \
    "${GITLEAKS_SHA}" "${tmp}/gitleaks.tar.gz"
  local member
  member="$(tar -tzf "${tmp}/gitleaks.tar.gz" | grep -E '(^|/)gitleaks$' | head -n 1)"
  [ -n "${member}" ] || { echo "gitleaks binary not found in archive" >&2; return 1; }
  tar -xzf "${tmp}/gitleaks.tar.gz" -O "${member}" > "${tmp}/gitleaks"
  chmod +x "${tmp}/gitleaks"
  bin_hash_matches "${tmp}/gitleaks" "${GITLEAKS_BIN_SHA}"
  mv -f "${tmp}/gitleaks" "${bin}"
}

install_cargo_audit() {
  local bin="${BIN_DIR}/cargo-audit"
  if bin_hash_matches "${bin}" "${CARGO_AUDIT_BIN_SHA}"; then
    return 0
  fi
  make_tmp
  local tmp="${MK_TMP}"
  download_verified \
    "https://github.com/rustsec/rustsec/releases/download/cargo-audit%2Fv0.23.0/cargo-audit-x86_64-unknown-linux-musl-v0.23.0.tgz" \
    "${CARGO_AUDIT_SHA}" "${tmp}/cargo-audit.tgz"
  local member
  member="$(tar -tzf "${tmp}/cargo-audit.tgz" | grep -E '(^|/)cargo-audit$' | head -n 1)"
  [ -n "${member}" ] || { echo "cargo-audit binary not found in archive" >&2; return 1; }
  tar -xzf "${tmp}/cargo-audit.tgz" -O "${member}" > "${tmp}/cargo-audit"
  chmod +x "${tmp}/cargo-audit"
  bin_hash_matches "${tmp}/cargo-audit" "${CARGO_AUDIT_BIN_SHA}"
  mv -f "${tmp}/cargo-audit" "${bin}"
}

install_binaryen() {
  local stamp="${TC}/binaryen/.archive.sha256"
  if stamp_matches "${stamp}" "${BINARYEN_SHA}" && bin_hash_matches "${TC}/binaryen/bin/wasm-opt" "${WASM_OPT_SHA}"; then
    return 0
  fi
  make_tmp
  local tmp="${MK_TMP}"
  download_verified \
    "https://github.com/WebAssembly/binaryen/releases/download/version_123/binaryen-version_123-x86_64-linux.tar.gz" \
    "${BINARYEN_SHA}" "${tmp}/binaryen.tar.gz"
  if tar -tzf "${tmp}/binaryen.tar.gz" | grep -Eq '(^/|(^|/)\.\.(/|$))'; then
    echo "unsafe path detected in binaryen archive" >&2
    return 1
  fi
  mkdir -p "${tmp}/extracted"
  tar --no-same-owner -xzf "${tmp}/binaryen.tar.gz" -C "${tmp}/extracted" --strip-components=1
  bin_hash_matches "${tmp}/extracted/bin/wasm-opt" "${WASM_OPT_SHA}"
  rm -rf "${TC}/binaryen"
  mv "${tmp}/extracted" "${TC}/binaryen"
  printf '%s\n' "${BINARYEN_SHA}" > "${stamp}"
}

case "${MODE}" in
  security) install_gitleaks; install_cargo_audit ;;
  wasm)     install_binaryen ;;
  all)      install_gitleaks; install_cargo_audit; install_binaryen ;;
  *)        echo "usage: $0 [security|wasm|all]" >&2; exit 2 ;;
esac
