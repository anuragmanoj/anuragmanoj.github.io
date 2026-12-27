# Architecture Decisions

## ADR-001: Zero-Dependency Rust 2021 Core with `#![forbid(unsafe_code)]`

- **Status:** Accepted
- **Date:** 2026-12-27
- **Summary:** Build the static site generator solely on Rust 2021 `std` with empty `[dependencies]` and `[dev-dependencies]`, no build scripts, no procedural macros, and `#![forbid(unsafe_code)]` in every crate root.
- **Rationale:** Guarantees fast clean builds (< 3s), deterministic byte-identical output, zero third-party supply-chain exposure, and auditable memory safety.
- **Alternatives Considered:** Existing static site generators (Zola, Hugo, Eleventy) and third-party template/CSV crates; rejected to maintain a zero-dependency auditable core.

## ADR-002: Fixed-Schema Escaped UTF-8 TSV Content Model

- **Status:** Accepted
- **Date:** 2026-12-27
- **Summary:** Store site metadata, navigation, projects, engineering studies, measurements, and asset manifests as UTF-8 TSV files with explicit `\\`, `\t`, and `\n` escapes and mandatory evidence fields.
- **Rationale:** Enables an `O(B)` single-pass state-machine parser without regex or YAML/TOML ambiguity while preventing unsupported claims and raw HTML/CSS/SVG interpolation.
- **Alternatives Considered:** Markdown with YAML frontmatter or JSON; rejected because frontmatter dialects introduce implicit parsing edge cases and raw HTML embedding risks.

## ADR-003: Strict Meta CSP, Zero JavaScript, and Standalone Static SVG Charts

- **Status:** Accepted
- **Date:** 2026-12-27
- **Summary:** Emit zero JavaScript, zero inline styles, zero inline event handlers, and place a strict meta CSP (`default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; object-src 'none'`) before every resource load. Render charts as bounded static SVG assets paired with equivalent HTML tables.
- **Rationale:** Eliminates client-side script execution and third-party trackers while keeping every visualization accessible to keyboard and screen-reader users across light and dark color schemes. Note that `frame-ancestors` requires an HTTP header at the hosting edge and is not claimed from meta CSP.
- **Alternatives Considered:** Client-side charting libraries and inline `<style>` tags; rejected because they violate the zero-JS and strict CSP invariants.

## ADR-004: Independent Standard-Library Validation and Python Parity Baseline

- **Status:** Accepted
- **Date:** 2026-12-27
- **Summary:** Validate generated output with an independent Python `std` validator (`html.parser`, `xml.etree.ElementTree`, restricted CSS grammar, WCAG 2.2 contrast math, and browser checks) and benchmark against an independent pure-Python generator required to produce byte-identical outputs.
- **Rationale:** Prevents self-grading bias and verifies both structural correctness and real end-to-end speedup across 10, 100, and 1,000 synthetic project workloads.
- **Alternatives Considered:** Self-hosted Rust-only assertions without cross-implementation parity; rejected because single-implementation tests can share blind spots.

## ADR-005: Bounded Static SVG Charts and Namespaced Chart Keys

- **Status:** Accepted
- **Date:** 2026-12-27
- **Summary:** Cap static SVG bar charts at 32 bars (`MAX_CHART_BARS = 32`) with bounded label/title/value lengths, namespace chart keys (`overview:benchmarks-speedup` vs `study:{slug}`), and always accompany figures with complete HTML data tables.
- **Rationale:** Keeps SVG dimensions strictly bounded even for 1,000-project workloads, prevents slug collisions with the overview chart, and ensures every data point remains accessible in semantic HTML tables without JavaScript.
- **Alternatives Considered:** Unbounded SVG heights scaling linearly with project count; rejected because 1,000-bar SVGs exceed safe coordinate bounds and degrade layout usability.
