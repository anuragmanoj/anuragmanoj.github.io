# Security Policy

## Supported Versions

Only the latest commit on `main` is actively maintained and receives security fixes.

## Threat Model and Hardening Invariants

`portfolio-ssg` is a zero-dependency Rust static site generator (`#![forbid(unsafe_code)]`) designed for untrusted or semi-trusted TSV content inputs:

- **No unsafe code and no runtime dependencies:** All parsing, route indexing, HTML/SVG rendering, and staged file publication use the Rust standard library only.
- **Path traversal and symlink isolation:** Relative asset paths and staged output paths are validated against empty segments, `.` / `..`, backslashes, and percent-encoded traversal (`%2e`, `%2f`, `%5c`). Content directories (including trailing-slash paths), TSV files, asset paths, and output targets reject symlinks (`O_NOFOLLOW | O_NONBLOCK` on Unix and `symlink_metadata` checks).
- **Bounded memory and file sizes:** Every TSV input file and static asset is capped at 16 MiB (`MAX_TSV_BYTES`, `MAX_ASSET_BYTES`). SVG bar charts are capped at 32 bars (`MAX_CHART_BARS`) with finite clamped coordinates.
- **Strict HTML/SVG escaping and CSP:** All dynamic fields pass through O(n) HTML escaping (`&`, `<`, `>`, `"`, `'`). Every generated HTML page emits a strict meta Content-Security-Policy (`default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; object-src 'none'`) with zero JavaScript and zero inline styles.
- **Private repository metadata boundary:** Projects marked `private` are rejected at parse time if a public `repo_url` is supplied.

## Reporting a Vulnerability

Please report security issues privately through GitHub Security Advisories on `anuragmanoj/anuragmanoj.github.io` rather than opening a public issue. Include a minimal reproducing input or command and expected vs. observed behavior.
