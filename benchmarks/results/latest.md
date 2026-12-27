# Verified Benchmark & Acceptance Report

## Environment

- **OS:** `Darwin-27.2.0-arm64`
- **CPU:** `Apple M4 Max`
- **Rust:** `rustc 1.96.0 (ac68faa20 2026-05-25) (Homebrew)`
- **Python:** `3.12.7`

## Acceptance Gates

- **Clean debug compile (3 fresh target dirs):** median `1364.732 ms` (target `< 3000.0 ms`, samples `[1459.925, 1364.732, 982.141]`) — `PASS`
- **Repeated build determinism (real portfolio):** `PASS` (`44 files byte-identical`)
- **Rust vs Python byte parity (real portfolio):** `PASS` (`44 files byte-identical`)
- **Independent static validation (HTML/links/SVG/CSS/CSP/WCAG):** `29 pages, 1 css, 14 svg, 0 errors` — `PASS`
- **Adversarial corruption rejection:** `PASS`
- **Real browser verification (light/dark x 390px/1280px):** engine `playwright-chrome`, checks `20`, errors `0` — `PASS`

## Synthetic Workload Benchmarks (Precompiled Subprocess End-to-End)

| Projects | Files | Parity | Rust Median (ms) | Rust p95 (ms) | Python Median (ms) | Python p95 (ms) | Speedup (x) |
|---:|---:|:---:|---:|---:|---:|---:|---:|
| 10 | 35 | PASS | 11.306 | 12.390 | 48.352 | 50.889 | 4.28x |
| 100 | 305 | PASS | 65.756 | 68.877 | 114.225 | 120.072 | 1.74x |
| 1000 | 3005 | PASS | 648.291 | 668.827 | 814.297 | 869.148 | 1.26x |
