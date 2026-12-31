<p align="right"><a href="https://anuragmanoj.github.io/quotes/"><kbd>Surprise</kbd></a></p>

# anuragmanoj.github.io

Clean-room, zero-dependency Rust 2021 (`#![forbid(unsafe_code)]`) static site generator and verified engineering portfolio hub.

## Architecture

`UTF-8 TSV content -> typed records -> validation -> HTML/CSS/SVG -> independent verification -> publication`

- **Zero external crates:** Standard library only (`[dependencies]` and `[dev-dependencies]` empty), no build scripts, no procedural macros.
- **Strict security baseline:** Every HTML page enforces a strict meta CSP (`default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; object-src 'none'`), zero JavaScript, zero inline styles, zero event handlers, and zero remote resources. Note: `frame-ancestors` requires an HTTP response header and is not enforced by meta CSP.
- **Accessible by construction:** Semantic landmarks (`<header>`, `<nav>`, `<main>`, `<footer>`), visible skip link, single `<h1>`, ordered headings, `:focus-visible`, `prefers-color-scheme` (light and dark), `prefers-reduced-motion`, responsive layout down to `390px`, WCAG 2.2 contrast >= 4.5 (normal text) / >= 3.0 (controls), and equivalent HTML data tables for every SVG chart.
- **Evidence-only content:** All 14 portfolio projects and 48 measurements are backed by traceable commits and test suites; public `anuragmanoj/*` repositories link directly to GitHub while private staging repositories (`mykalkiai/kalki-fl`) remain labeled private without public links.

## Quick Start

```bash
cargo build --release --locked --offline
./target/release/portfolio-ssg check --input content --assets assets
./target/release/portfolio-ssg build --input content --assets assets --output dist
```

## Verification & Measured Benchmarks

Run the full verification and benchmark suite:

```bash
cargo test --locked --offline
python3 benchmarks/bench.py --verify --browser --runs 21
```

Measured on `Darwin-27.2.0-arm64` (`Apple M4 Max`, `rustc 1.96.0`, `Python 3.12.7`) — full raw samples in [benchmarks/results/latest.json](benchmarks/results/latest.json) and [benchmarks/results/latest.md](benchmarks/results/latest.md):

- **Clean debug compile (`cargo build --locked --offline`, 3 fresh target dirs):** median `1150.583 ms` (target `< 3000 ms`)
- **Build determinism & Python baseline parity:** `44 files byte-identical` across repeated builds and cross-language generation
- **Independent static validation (`benchmarks/validate.py`):** `29 pages, 1 css, 14 svg, 0 errors` (adversarial corruptions rejected)
- **Real browser verification (`benchmarks/browser.py`):** `20 checks, 0 errors` across light/dark themes and `390px`/`1280px` viewports

| Synthetic Projects | Generated Files | Byte Parity | Rust Median (ms) | Rust p95 (ms) | Python Median (ms) | Python p95 (ms) | Speedup |
|---:|---:|:---:|---:|---:|---:|---:|---:|
| 10 | 35 | PASS | 11.590 | 12.622 | 48.010 | 51.119 | 4.14x |
| 100 | 305 | PASS | 62.963 | 66.351 | 113.062 | 118.343 | 1.80x |
| 1000 | 3005 | PASS | 640.652 | 748.690 | 825.794 | 904.293 | 1.29x |

See [contracts/CONTRACT.json](contracts/CONTRACT.json) and [DECISIONS.md](DECISIONS.md) for frozen acceptance gates and architecture records.

## Deployment

GitHub Pages builds and validates the site via `.github/workflows/pages.yml` (`portfolio-ssg check` -> `build` -> `benchmarks/validate.py dist`) before publishing to `https://anuragmanoj.github.io`.
