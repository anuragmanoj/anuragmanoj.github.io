#![forbid(unsafe_code)]

//! Clean-room, zero-dependency static site generator for verified engineering portfolios.

pub mod model;
pub mod output;
pub mod parse;
pub mod render;
pub mod routes;
pub mod svg;

/// Crate version reported by the CLI.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Strict Content-Security-Policy emitted on every generated HTML page.
pub const STRICT_META_CSP: &str = "default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; object-src 'none'";
