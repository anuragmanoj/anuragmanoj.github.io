#![forbid(unsafe_code)]

//! Typed domain records and validation invariants for the portfolio site.

use std::error::Error;
use std::fmt;

/// Maximum ASCII byte length of a slug identifier.
pub const MAX_SLUG_BYTES: usize = 64;

/// Validation error produced when constructing domain records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    EmptyField {
        field: &'static str,
    },
    ControlCharacter {
        field: &'static str,
    },
    InvalidSlug {
        value: String,
    },
    InvalidOrder {
        field: &'static str,
        value: u32,
    },
    InvalidVisibility {
        value: String,
    },
    InvalidMetricValue {
        field: &'static str,
        reason: &'static str,
    },
    InvalidUrl {
        field: &'static str,
        reason: &'static str,
    },
    InvalidPath {
        reason: &'static str,
    },
    UnsupportedMediaType {
        media_type: String,
    },
    PrivateRepoUrlNotAllowed {
        slug: String,
    },
    IncompleteFigureMetadata {
        slug: String,
    },
    DuplicateId {
        kind: &'static str,
        id: String,
    },
    MissingReference {
        kind: &'static str,
        slug: String,
    },
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField { field } => write!(f, "field `{field}` must not be empty"),
            Self::ControlCharacter { field } => {
                write!(f, "field `{field}` contains disallowed control characters")
            }
            Self::InvalidSlug { value } => write!(f, "invalid slug: {value:?}"),
            Self::InvalidOrder { field, value } => {
                write!(f, "field `{field}` must be positive, got {value}")
            }
            Self::InvalidVisibility { value } => write!(f, "invalid visibility: {value:?}"),
            Self::InvalidMetricValue { field, reason } => {
                write!(f, "invalid value for `{field}`: {reason}")
            }
            Self::InvalidUrl { field, reason } => write!(f, "invalid URL for `{field}`: {reason}"),
            Self::InvalidPath { reason } => write!(f, "invalid relative asset path: {reason}"),
            Self::UnsupportedMediaType { media_type } => {
                write!(f, "unsupported asset media type: {media_type:?}")
            }
            Self::PrivateRepoUrlNotAllowed { slug } => {
                write!(
                    f,
                    "private project `{slug}` must not publish a public repo URL"
                )
            }
            Self::IncompleteFigureMetadata { slug } => {
                write!(
                    f,
                    "study `{slug}` must provide both figure_title and figure_caption or neither"
                )
            }
            Self::DuplicateId { kind, id } => write!(f, "duplicate {kind} identifier: `{id}`"),
            Self::MissingReference { kind, slug } => {
                write!(f, "{kind} references unknown project slug: `{slug}`")
            }
        }
    }
}

impl Error for DomainError {}

/// Validates a non-empty single-line UTF-8 string free of ASCII control characters.
pub fn validate_single_line(field: &'static str, value: &str) -> Result<String, DomainError> {
    if value.trim().is_empty() {
        return Err(DomainError::EmptyField { field });
    }
    if value.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err(DomainError::ControlCharacter { field });
    }
    Ok(value.to_string())
}

/// Validates a non-empty UTF-8 string allowing LF line breaks (`\n`) but no other control chars.
pub fn validate_multiline(field: &'static str, value: &str) -> Result<String, DomainError> {
    if value.trim().is_empty() {
        return Err(DomainError::EmptyField { field });
    }
    if value.bytes().any(|b| (b < 0x20 && b != b'\n') || b == 0x7F) {
        return Err(DomainError::ControlCharacter { field });
    }
    Ok(value.to_string())
}

/// Validates `[a-z0-9]+(-[a-z0-9]+)*` up to 64 ASCII bytes without regex.
pub fn validate_slug(value: &str) -> Result<String, DomainError> {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_SLUG_BYTES {
        return Err(DomainError::InvalidSlug {
            value: value.to_string(),
        });
    }
    let mut prev_hyphen = true;
    for &b in bytes {
        match b {
            b'a'..=b'z' | b'0'..=b'9' => prev_hyphen = false,
            b'-' if !prev_hyphen => prev_hyphen = true,
            _ => {
                return Err(DomainError::InvalidSlug {
                    value: value.to_string(),
                });
            }
        }
    }
    if prev_hyphen {
        return Err(DomainError::InvalidSlug {
            value: value.to_string(),
        });
    }
    Ok(value.to_string())
}

fn contains_encoded_traversal(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c")
}

/// Validates an external HTTPS destination URL offline.
pub fn validate_https_url(field: &'static str, value: &str) -> Result<String, DomainError> {
    if value.is_empty() {
        return Err(DomainError::EmptyField { field });
    }
    if value.bytes().any(|b| b <= 0x20 || b == 0x7F || b == b'\\') {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "contains whitespace, control character, or backslash",
        });
    }
    if contains_encoded_traversal(value) {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "contains encoded path traversal",
        });
    }
    let Some(rest) = value.strip_prefix("https://") else {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "must use https:// scheme",
        });
    };
    let (authority, path_part) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty()
        || authority.contains('@')
        || !authority.contains('.')
        || authority.starts_with('.')
        || authority.ends_with('.')
        || authority.contains("..")
        || !authority
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "invalid HTTPS host authority",
        });
    }
    let path_only = path_part.split(['?', '#']).next().unwrap_or("");
    if path_only
        .split('/')
        .any(|seg| seg == "." || seg == ".." || seg.contains(".."))
    {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "path contains dot-segment traversal",
        });
    }
    Ok(value.to_string())
}

/// Validates a root-relative internal route (optional `#fragment`).
pub fn validate_internal_route(field: &'static str, value: &str) -> Result<String, DomainError> {
    if !value.starts_with('/') || value.starts_with("//") {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "internal route must start with a single `/`",
        });
    }
    if value
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7F || b == b'\\' || b == b'?')
    {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "contains disallowed character",
        });
    }
    if contains_encoded_traversal(value) {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "contains encoded traversal",
        });
    }
    let (path, frag) = match value.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (value, None),
    };
    if let Some(fragment) = frag {
        validate_slug(fragment).map_err(|_| DomainError::InvalidUrl {
            field,
            reason: "fragment must be a valid slug identifier",
        })?;
    }
    if path != "/" {
        let trimmed = path.strip_prefix('/').unwrap_or(path);
        let trimmed = trimmed.strip_suffix('/').unwrap_or(trimmed);
        for seg in trimmed.split('/') {
            if seg.is_empty() || seg == "." || seg == ".." {
                return Err(DomainError::InvalidUrl {
                    field,
                    reason: "contains empty or traversal path segment",
                });
            }
            if !seg
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
            {
                return Err(DomainError::InvalidUrl {
                    field,
                    reason: "path segment contains unsupported character",
                });
            }
        }
    }
    Ok(value.to_string())
}

/// Validates a relative asset path free of traversal, backslashes, and leading slashes.
pub fn validate_relative_asset_path(value: &str) -> Result<String, DomainError> {
    if value.is_empty() || value.starts_with('/') || value.ends_with('/') {
        return Err(DomainError::InvalidPath {
            reason: "must be a non-empty relative file path",
        });
    }
    if value.bytes().any(|b| b <= 0x20 || b == 0x7F || b == b'\\')
        || contains_encoded_traversal(value)
    {
        return Err(DomainError::InvalidPath {
            reason: "contains disallowed or encoded traversal characters",
        });
    }
    for seg in value.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(DomainError::InvalidPath {
                reason: "contains empty or dot path segment",
            });
        }
        if !seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        {
            return Err(DomainError::InvalidPath {
                reason: "segment contains unsupported characters",
            });
        }
    }
    Ok(value.to_string())
}
