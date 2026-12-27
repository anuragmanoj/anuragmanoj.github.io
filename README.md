# anuragmanoj.github.io

Clean-room, zero-dependency Rust 2021 (`#![forbid(unsafe_code)]`) static site generator and verified engineering portfolio hub.

## Architecture

`UTF-8 TSV content -> typed records -> validation -> HTML/CSS/SVG -> independent verification -> publication`

- **Zero external crates:** Standard library only (`[dependencies]` and `[dev-dependencies]` empty), no build scripts, no procedural macros.
- **Strict security baseline:** Every HTML page enforces a strict meta CSP (`default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; object-src 'none'`), zero JavaScript, zero inline styles, zero event handlers, and zero remote resources. Note: `frame-ancestors` requires an HTTP response header and is not enforced by meta CSP.
- **Accessible by construction:** Semantic landmarks (`<header>`, `<nav>`, `<main>`, `<footer>`), visible skip link, single `<h1>`, ordered headings, `:focus-visible`, `prefers-color-scheme` (light and dark), `prefers-reduced-motion`, responsive layout down to `390px`, and equivalent HTML data tables for every SVG chart.
- **Evidence-only content:** All portfolio measurements are backed by traceable verification references; private staging repositories are explicitly labeled as private without false public links.

## Quick Start

```bash
cargo build --release --locked --offline
./target/release/portfolio-ssg build --input content --assets assets --output dist
```

## Verification & Benchmarks

See [contracts/CONTRACT.json](contracts/CONTRACT.json) and [DECISIONS.md](DECISIONS.md) for frozen acceptance gates and architecture records.
