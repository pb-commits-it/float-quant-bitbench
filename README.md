# float-quant-bitbench

Self-contained (`0` external requests, `0` runtime JavaScript dependencies, `0` crates.io dependencies) bit-level floating-point and AI block-quantization surgical bench compiled from `#![no_std]` Rust (`#![forbid(unsafe_code)]` in `bitbench-core`) to WebAssembly (`26.85 KiB` raw `.wasm`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./assets/architecture-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="./assets/architecture-light.svg">
  <img alt="float-quant-bitbench architecture, reference CPU benchmarks, and exhaustive oracle verification matrix" src="./assets/architecture-light.svg" width="1280">
</picture>

## Why This Exists

Numerical bugs in inference runtimes and training loops usually live at bit-level boundaries that decimal printers hide:

- **`0.1 + 0.2` in `FP64`** lands at `0x3fd3333333333334`, exactly `0.3000000000000000444089209850062616169452667236328125` (`+4.44e-17` above `0.3`).
- **`FP64` `2^-1074`** (`0x0000000000000001`) requires `1,076` exact decimal characters (`1,077` with `-`), rendered cleanly via a fixed `#![no_std]` `[u8; 1152]` base-`10^9` limb buffer.
- **`OCP FP8 E4M3FN`** has no Infinity: `0x7E` is max finite `448.0`, and flipping bit `0` (`0x7F`) turns it directly into `NaN`.
- **`OCP MXFP4`** (`E2M1` + shared `E8M0`) defines scale byte `0xFF` as `NaN` across all `32` elements in the microscaling block, including `±0.0` (OCP MX v1.0 §5.4.1).
- **GGUF `block_q4_K`** packs `256` weights (`4.50` bpw) into `144` bytes with 6-bit packed `(sc, m)` scales/mins and reconstructs `w = d * sc * q - dmin * m`, where a single outlier inflates the super-block scale and elevates RMSE across non-outlier weights.
- **Swamping (`1e8 + 1.0 - 1e8` in `FP32`) & 256-way FP8 dot-product stall:** `FP32` loses `100%` of `1.0` because `ULP(1e8) = 8.0` (Neumaier summation recovers `1.0`, matching an exact `i128` dyadic accumulator). In the 256-way `FP8` dot product, the opening `+256.0` spike pushes the `FP8` accumulator into `ULP(256) = 32` (`E4M3`, min RNE step `8`) / `64` (`E5M2`, min RNE step `16`), stalling at `256` across all `254` middle terms (`max |prod| = 3.25` / `3.5`) before the final `-256.0` cancels to `0` (`|err| = exact`).

## Supported Binary Layouts

| Format | Width | Bit Layout | Corner-Case Contract |
|---|---:|---|---|
| `FP64` | 64 b | `1 S \| 11 E (bias 1023) \| 52 M` | Exact `[u8; 1152]` expansion up to `2^-1074` (`1,076` chars) |
| `FP32` | 32 b | `1 S \| 8 E (bias 127) \| 23 M` | Exact expansion up to `2^-149` (`151` chars) |
| `FP16` | 16 b | `1 S \| 5 E (bias 15) \| 10 M` | Exhaustive `65,536`-state oracle (`0` ULP error) |
| `BF16` | 16 b | `1 S \| 8 E (bias 127) \| 7 M` | Exhaustive `65,536`-state oracle (`0` ULP error) |
| `OCP E4M3` | 8 b | `1 S \| 4 E (bias 7) \| 3 M` | OCP v1.0 `E4M3FN`: max `448.0`, `NaN = 0x7F/0xFF`, no Inf |
| `OCP E5M2` | 8 b | `1 S \| 5 E (bias 15) \| 2 M` | OCP v1.0: max `57344.0`, IEEE Inf/NaN, `SATFINITE` support |
| `OCP MXFP4` | 12 b / 17 B | `8 E8M0 \| 1 S \| 2 E \| 1 M` | `E8M0 = 0xFF => NaN` across all 32 block elements |
| `Posit16 (es=1)` | 16 b | `1 S \| var R \| <=1 E \| var F` | `useed = 4`, `0x8000 = NaR`, `2^±27` geometric-mean tie |
| `GGUF Q4_K` | 144 B / 256 w | `d(2) \| dmin(2) \| scales(12) \| qs(128)` | `get_scale_min_k4` 6-bit unpack; `w = d * sc * q - dmin * m` |

All scalar formats support 5 rounding modes (`RNE`, `RTZ`, `RTN`, `RTP`, `RNA`), flush-to-zero (`FTZ`), saturation (`SAT`), ULP neighbor stepping, and deterministic URL hash round-trips (`#fmt=fp64&bits=0x3fd3333333333334&rm=rne&ftz=0&sat=0&mode=scalar&demo=q4k`).

## Measured Artifacts & Reference CPU Benchmarks

Measured on `AMD Ryzen 7 9700X 8-Core Processor` (Linux x86_64, Rust `1.85.0`, `binaryen version_123`, Node `v24.8.0`, Chrome `159`). **GPU: not measured (100% CPU).**

### Artifact Sizes (`<90 KiB` raw WASM budget)

| Artifact | Uncompressed | Gzip (`-9`) | Brotli (`-11`) | Notes |
|---|---:|---:|---:|---|
| `dist/bitbench.wasm` | `27,493 B` (`26.85 KiB`) | `13,138 B` (`12.83 KiB`) | `11,648 B` (`11.38 KiB`) | `32,511 B` before `wasm-opt -Oz`; `0` WASM imports; exact `4 MiB` linear memory cap |
| `web/dist/bitbench-wasm.js` | `36,880 B` (`36.02 KiB`) | `17,357 B` (`16.95 KiB`) | `15,840 B` (`15.47 KiB`) | Same-origin embedded script keeping CSP `connect-src 'none'` (`0` fetch/XHR) |
| `web/dist/app.js` | `28,626 B` (`27.96 KiB`) | `9,538 B` (`9.31 KiB`) | — | Zero runtime JS dependencies |
| `web/assets/fonts/*.woff2` | `155,592 B` (`151.95 KiB`, 8 files) | — | — | Bundled SIL OFL 1.1 (`Instrument Serif`, `Inter Tight`, `IBM Plex Mono`; see `SOURCES.md`) |

### Reference CPU Micro-Benchmarks (`node tools/bench_wasm.mjs dist/bitbench.wasm`)

| Operation | Samples (`n`) | p50 (ms) | p95 (ms) | GPU |
|---|---:|---:|---:|---|
| Cold `WebAssembly.instantiate` | 30 | `0.2305` | `2.2032` | not measured |
| `FP64` `2^-1074` (`1,076`-char exact decode) | 200 | `0.0227` | `0.0518` | not measured |
| `Q4_K` 256-weight outlier quantize + dequantize | 200 | `0.0248` | `0.0351` | not measured |
| 256-way `FP8` dot product (5 accumulators) | 200 | `0.1782` | `0.2616` | not measured |

## Verification

```bash
./scripts/verify.sh && ./scripts/security.sh
```

- `./scripts/verify.sh` checks `rustfmt`, `clippy -D warnings`, exhaustive Rust tests (`cargo test --workspace --locked --release`), builds the `<90 KiB` WASM bundle, runs headless Node WASM checks, reproducible CPU benchmarks, independent Python `Fraction`/`Decimal` WASM + live Chrome DOM oracle (including the 256-way `E4M3`/`E5M2` dot-product stall diagnosis), offline web build, URL-state tests, SVG plate drift check, and the 24-state (`Scalar` + `Block`) Chrome CDP + `axe-core` + CSP + `>=44px` + `>=8%` SVG headroom suite.
- `./scripts/security.sh` installs SHA-256-pinned scanners and runs `gitleaks dir`, `gitleaks git`, `cargo-audit`, and `npm audit --audit-level=high` on `web/`.

```bash
# Run standalone CPU micro-benchmarks (writes dist/bench.json)
node tools/bench_wasm.mjs dist/bitbench.wasm dist/bench.json

# Serve the offline web bundle locally on 127.0.0.1:4173 (strict CSP, 0 external calls)
node web/tools/serve_local.mjs
```

## Verification Architecture

1. **Exhaustive Rust Oracle (`crates/bitbench-core/tests/exhaustive_oracle.rs`):** iterates all `256` `E4M3`/`E5M2` states, all `65,536` `FP16`/`BF16`/`Posit16` states, and all `4,096` scalar `MXFP4` states across all 5 rounding modes (`0` ULP error), plus `FP64` `±2^-1074` (`1,076`/`1,077` chars), `f64::MAX` (`309` chars), and `FP32` `2^-149` (`151` chars).
2. **Independent Python UI Oracle (`tools/verify_ui_oracle.py`, invoked with `python3 -I`):** scrapes live raw hex, exact decimals, ULP neighbors, ULP spacing, `E4M3` `448`/`NaN`, `MXFP4` `E8M0=0xFF`, 144-byte `Q4_K` weights, and both `E4M3`/`E5M2` 256-way dot-product accumulator stall diagnoses directly from Chrome's rendered DOM, then independently derives every expected value purely from raw bits via Python `fractions.Fraction`, `decimal.Decimal` (`prec = 2000`), and `struct` (with explicit checks immune to `python3 -O`).
3. **24-State Headless Chrome CDP & Accessibility (`web/tools/verify_ui_cdp.mjs`):** verifies `1024×768`, `1170×800`, `1280×720`, `1440×900`, `1920×1080`, and `390×844` in both light and dark themes across both `Scalar Formats` and `Block Quant & Swamping` modes (`24` states total, `?still=1`) for `0px` horizontal overflow, `0` `axe-core` violations, `0` console/browser-log errors, `0` CSP violations, `0` external/fetch requests, `>= 44px` interactive targets, live bit-click DOM mutation, prototype-key URL resilience, and `>= 8%` SVG text headroom across all `73` labels per plate.

## License

MIT License — see [`LICENSE`](./LICENSE). Bundled fonts (`Instrument Serif`, `Inter Tight`, `IBM Plex Mono`) are distributed under the SIL Open Font License 1.1 (`web/assets/fonts/OFL-LICENSE.txt`, provenance and SHA-256 digests in `web/assets/fonts/SOURCES.md`).
