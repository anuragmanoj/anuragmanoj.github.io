#![forbid(unsafe_code)]

//! Single-pass O(B) UTF-8 TSV decoder and typed site content loader.

use std::error::Error;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Read;
#[cfg(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64")
    )
))]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::model::{
    Asset, DomainError, Measurement, NavItem, Project, Site, SiteMeta, Study, Visibility,
};

/// Upper bound on any single TSV content file (16 MiB).
pub const MAX_TSV_BYTES: u64 = 16 * 1024 * 1024;

pub const SITE_HEADERS: &[&str] = &[
    "title",
    "tagline",
    "author",
    "description",
    "base_url",
    "github_url",
];
pub const NAV_HEADERS: &[&str] = &["order", "label", "href", "external"];
pub const PROJECT_HEADERS: &[&str] = &[
    "order",
    "slug",
    "title",
    "category",
    "visibility",
    "repo_name",
    "summary",
    "description",
    "repo_url",
];
pub const STUDY_HEADERS: &[&str] = &[
    "order",
    "project_slug",
    "title",
    "methodology",
    "limitations",
    "figure_title",
    "figure_caption",
];
pub const MEASUREMENT_HEADERS: &[&str] = &[
    "order",
    "id",
    "project_slug",
    "metric",
    "value",
    "unit",
    "workload",
    "environment",
    "command",
    "evidence",
];
pub const ASSET_HEADERS: &[&str] = &["path", "media_type", "alt_text"];

/// Decoded TSV record with 1-based line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TsvRow {
    pub line: usize,
    pub fields: Vec<String>,
}

/// Errors returned during TSV file loading, decoding, or schema conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Io {
        file: String,
        detail: String,
    },
    SymlinkRejected {
        file: String,
    },
    FileTooLarge {
        file: String,
        limit: u64,
    },
    InvalidUtf8 {
        file: String,
    },
    BomNotAllowed {
        file: String,
    },
    ControlChar {
        file: String,
        line: usize,
    },
    InvalidEscape {
        file: String,
        line: usize,
        ch: char,
    },
    UnterminatedEscape {
        file: String,
        line: usize,
    },
    MissingHeader {
        file: String,
    },
    HeaderMismatch {
        file: String,
        expected: String,
        found: String,
    },
    ColumnCount {
        file: String,
        line: usize,
        expected: usize,
        found: usize,
    },
    InvalidField {
        file: String,
        line: usize,
        field: &'static str,
        detail: String,
    },
    RowCount {
        file: String,
        expected: &'static str,
        found: usize,
    },
    Domain {
        file: String,
        line: usize,
        err: DomainError,
    },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { file, detail } => write!(f, "{file}: I/O error: {detail}"),
            Self::SymlinkRejected { file } => write!(f, "{file}: symlinks are not allowed"),
            Self::FileTooLarge { file, limit } => {
                write!(f, "{file}: exceeds maximum size of {limit} bytes")
            }
            Self::InvalidUtf8 { file } => write!(f, "{file}: file is not valid UTF-8"),
            Self::BomNotAllowed { file } => write!(f, "{file}: UTF-8 BOM is not allowed"),
            Self::ControlChar { file, line } => {
                write!(f, "{file}:{line}: disallowed control character")
            }
            Self::InvalidEscape { file, line, ch } => {
                write!(f, "{file}:{line}: unknown escape sequence `\\{ch}`")
            }
            Self::UnterminatedEscape { file, line } => {
                write!(f, "{file}:{line}: trailing backslash at end of input")
            }
            Self::MissingHeader { file } => write!(f, "{file}: empty file (missing header row)"),
            Self::HeaderMismatch {
                file,
                expected,
                found,
            } => write!(
                f,
                "{file}: header mismatch (expected `{expected}`, got `{found}`)"
            ),
            Self::ColumnCount {
                file,
                line,
                expected,
                found,
            } => write!(f, "{file}:{line}: expected {expected} columns, got {found}"),
            Self::InvalidField {
                file,
                line,
                field,
                detail,
            } => write!(f, "{file}:{line}: invalid `{field}`: {detail}"),
            Self::RowCount {
                file,
                expected,
                found,
            } => write!(f, "{file}: expected {expected} rows, got {found}"),
            Self::Domain { file, line, err } => write!(f, "{file}:{line}: {err}"),
        }
    }
}

impl Error for ParseError {}

fn finalize_row(
    file: &str,
    line: usize,
    fields: Vec<String>,
    expected_headers: &[&str],
    header_seen: &mut bool,
    rows: &mut Vec<TsvRow>,
) -> Result<(), ParseError> {
    if !*header_seen {
        let found_vec: Vec<&str> = fields.iter().map(String::as_str).collect();
        if found_vec != expected_headers {
            return Err(ParseError::HeaderMismatch {
                file: file.to_string(),
                expected: expected_headers.join("\\t"),
                found: found_vec.join("\\t"),
            });
        }
        *header_seen = true;
        return Ok(());
    }
    if fields.len() != expected_headers.len() {
        return Err(ParseError::ColumnCount {
            file: file.to_string(),
            line,
            expected: expected_headers.len(),
            found: fields.len(),
        });
    }
    rows.push(TsvRow { line, fields });
    Ok(())
}

/// Single-pass O(B) state machine decoding escaped UTF-8 TSV content with incremental schema checks.
pub fn parse_tsv(
    file: &str,
    input: &str,
    expected_headers: &[&str],
) -> Result<Vec<TsvRow>, ParseError> {
    if input.starts_with('\u{FEFF}') {
        return Err(ParseError::BomNotAllowed {
            file: file.to_string(),
        });
    }
    if input.is_empty() {
        return Err(ParseError::MissingHeader {
            file: file.to_string(),
        });
    }

    let mut rows: Vec<TsvRow> = Vec::new();
    let mut current_row: Vec<String> = Vec::with_capacity(expected_headers.len());
    let mut current_field = String::new();
    let mut in_escape = false;
    let mut header_seen = false;
    let mut line: usize = 1;
    let mut row_has_data = false;

    for ch in input.chars() {
        if in_escape {
            match ch {
                '\\' => current_field.push('\\'),
                't' => current_field.push('\t'),
                'n' => current_field.push('\n'),
                other => {
                    return Err(ParseError::InvalidEscape {
                        file: file.to_string(),
                        line,
                        ch: other,
                    });
                }
            }
            in_escape = false;
            continue;
        }
        match ch {
            '\\' => {
                in_escape = true;
                row_has_data = true;
            }
            '\t' => {
                current_row.push(std::mem::take(&mut current_field));
                if header_seen && current_row.len() >= expected_headers.len() {
                    return Err(ParseError::ColumnCount {
                        file: file.to_string(),
                        line,
                        expected: expected_headers.len(),
                        found: current_row.len() + 1,
                    });
                }
                row_has_data = true;
            }
            '\n' => {
                current_row.push(std::mem::take(&mut current_field));
                let fields = std::mem::take(&mut current_row);
                finalize_row(
                    file,
                    line,
                    fields,
                    expected_headers,
                    &mut header_seen,
                    &mut rows,
                )?;
                line += 1;
                row_has_data = false;
            }
            c if c.is_control() => {
                return Err(ParseError::ControlChar {
                    file: file.to_string(),
                    line,
                });
            }
            c => {
                current_field.push(c);
                row_has_data = true;
            }
        }
    }

    if in_escape {
        return Err(ParseError::UnterminatedEscape {
            file: file.to_string(),
            line,
        });
    }
    if row_has_data {
        current_row.push(current_field);
        finalize_row(
            file,
            line,
            current_row,
            expected_headers,
            &mut header_seen,
            &mut rows,
        )?;
    }
    if !header_seen {
        return Err(ParseError::MissingHeader {
            file: file.to_string(),
        });
    }
    Ok(rows)
}

fn open_regular_no_follow(path: &Path, filename: &str) -> Result<File, ParseError> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| ParseError::Io {
        file: filename.to_string(),
        detail: e.to_string(),
    })?;
    if meta.file_type().is_symlink() {
        return Err(ParseError::SymlinkRejected {
            file: filename.to_string(),
        });
    }
    if !meta.file_type().is_file() {
        return Err(ParseError::Io {
            file: filename.to_string(),
            detail: "path is not a regular file".to_string(),
        });
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "macos")]
    opts.custom_flags(0x0100 | 0x0004); // O_NOFOLLOW | O_NONBLOCK
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "x86")))]
    opts.custom_flags(0o400_000 | 0o4000); // O_NOFOLLOW | O_NONBLOCK
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    opts.custom_flags(0o100_000 | 0o4000); // O_NOFOLLOW | O_NONBLOCK

    let file = opts.open(path).map_err(|e| {
        if matches!(e.raw_os_error(), Some(40 | 62)) {
            ParseError::SymlinkRejected {
                file: filename.to_string(),
            }
        } else {
            ParseError::Io {
                file: filename.to_string(),
                detail: e.to_string(),
            }
        }
    })?;
    let handle_meta = file.metadata().map_err(|e| ParseError::Io {
        file: filename.to_string(),
        detail: e.to_string(),
    })?;
    if !handle_meta.is_file() {
        return Err(ParseError::Io {
            file: filename.to_string(),
            detail: "path is not a regular file".to_string(),
        });
    }
    Ok(file)
}

fn read_tsv_file(content_dir: &Path, filename: &str) -> Result<String, ParseError> {
    let path = content_dir.join(filename);
    let file = open_regular_no_follow(&path, filename)?;
    let mut buf = Vec::new();
    file.take(MAX_TSV_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| ParseError::Io {
            file: filename.to_string(),
            detail: e.to_string(),
        })?;
    if (buf.len() as u64) > MAX_TSV_BYTES {
        return Err(ParseError::FileTooLarge {
            file: filename.to_string(),
            limit: MAX_TSV_BYTES,
        });
    }
    String::from_utf8(buf).map_err(|_| ParseError::InvalidUtf8 {
        file: filename.to_string(),
    })
}

fn parse_u32_field(
    file: &str,
    line: usize,
    field: &'static str,
    raw: &str,
) -> Result<u32, ParseError> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ParseError::InvalidField {
            file: file.to_string(),
            line,
            field,
            detail: format!("expected unsigned integer, got {raw:?}"),
        });
    }
    raw.parse::<u32>().map_err(|e| ParseError::InvalidField {
        file: file.to_string(),
        line,
        field,
        detail: e.to_string(),
    })
}

fn parse_bool_field(
    file: &str,
    line: usize,
    field: &'static str,
    raw: &str,
) -> Result<bool, ParseError> {
    match raw {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ParseError::InvalidField {
            file: file.to_string(),
            line,
            field,
            detail: format!("expected `true` or `false`, got {raw:?}"),
        }),
    }
}

fn parse_f64_field(
    file: &str,
    line: usize,
    field: &'static str,
    raw: &str,
) -> Result<f64, ParseError> {
    if raw.is_empty()
        || raw != raw.trim()
        || raw.starts_with('+')
        || raw.starts_with('-')
        || !raw.is_ascii()
    {
        return Err(ParseError::InvalidField {
            file: file.to_string(),
            line,
            field,
            detail: format!("expected nonnegative decimal number, got {raw:?}"),
        });
    }
    let val = raw.parse::<f64>().map_err(|e| ParseError::InvalidField {
        file: file.to_string(),
        line,
        field,
        detail: e.to_string(),
    })?;
    if !val.is_finite() || val < 0.0 {
        return Err(ParseError::InvalidField {
            file: file.to_string(),
            line,
            field,
            detail: format!("expected finite nonnegative value, got {raw:?}"),
        });
    }
    Ok(val)
}

fn map_domain(file: &str, line: usize, err: DomainError) -> ParseError {
    ParseError::Domain {
        file: file.to_string(),
        line,
        err,
    }
}

fn is_macos_root_alias(path: &Path) -> bool {
    cfg!(target_os = "macos") && (path == Path::new("/tmp") || path == Path::new("/var"))
}

fn check_no_symlink_components(path: &Path) -> Result<(), ParseError> {
    let mut cur = std::path::PathBuf::new();
    for comp in path.components() {
        cur.push(comp);
        if matches!(
            comp,
            std::path::Component::RootDir
                | std::path::Component::Prefix(_)
                | std::path::Component::CurDir
                | std::path::Component::ParentDir
        ) || is_macos_root_alias(&cur)
        {
            continue;
        }
        let meta = std::fs::symlink_metadata(&cur).map_err(|e| ParseError::Io {
            file: "content".to_string(),
            detail: e.to_string(),
        })?;
        if meta.file_type().is_symlink() {
            return Err(ParseError::SymlinkRejected {
                file: "content".to_string(),
            });
        }
    }
    Ok(())
}

/// Loads and validates all fixed-schema TSV files from `content_dir`.
pub fn load_site(content_dir: &Path) -> Result<Site, ParseError> {
    let content_clean: std::path::PathBuf = content_dir.components().collect();
    check_no_symlink_components(&content_clean)?;
    let dir_meta = std::fs::symlink_metadata(&content_clean).map_err(|e| ParseError::Io {
        file: "content".to_string(),
        detail: e.to_string(),
    })?;
    if dir_meta.file_type().is_symlink() {
        return Err(ParseError::SymlinkRejected {
            file: "content".to_string(),
        });
    }
    if !dir_meta.is_dir() {
        return Err(ParseError::Io {
            file: "content".to_string(),
            detail: "content path is not a directory".to_string(),
        });
    }
    let site_raw = read_tsv_file(&content_clean, "site.tsv")?;
    let site_rows = parse_tsv("site.tsv", &site_raw, SITE_HEADERS)?;
    if site_rows.len() != 1 {
        return Err(ParseError::RowCount {
            file: "site.tsv".to_string(),
            expected: "exactly 1",
            found: site_rows.len(),
        });
    }
    let sr = &site_rows[0];
    let meta = SiteMeta::new(
        &sr.fields[0],
        &sr.fields[1],
        &sr.fields[2],
        &sr.fields[3],
        &sr.fields[4],
        &sr.fields[5],
    )
    .map_err(|e| map_domain("site.tsv", sr.line, e))?;

    let nav_raw = read_tsv_file(&content_clean, "nav.tsv")?;
    let nav_rows = parse_tsv("nav.tsv", &nav_raw, NAV_HEADERS)?;
    if nav_rows.is_empty() {
        return Err(ParseError::RowCount {
            file: "nav.tsv".to_string(),
            expected: "at least 1",
            found: 0,
        });
    }
    let mut nav = Vec::with_capacity(nav_rows.len());
    for row in &nav_rows {
        let order = parse_u32_field("nav.tsv", row.line, "order", &row.fields[0])?;
        let external = parse_bool_field("nav.tsv", row.line, "external", &row.fields[3])?;
        nav.push(
            NavItem::new(order, &row.fields[1], &row.fields[2], external)
                .map_err(|e| map_domain("nav.tsv", row.line, e))?,
        );
    }

    let proj_raw = read_tsv_file(&content_clean, "projects.tsv")?;
    let proj_rows = parse_tsv("projects.tsv", &proj_raw, PROJECT_HEADERS)?;
    let mut projects = Vec::with_capacity(proj_rows.len());
    for row in &proj_rows {
        let order = parse_u32_field("projects.tsv", row.line, "order", &row.fields[0])?;
        let vis = Visibility::parse(&row.fields[4])
            .map_err(|e| map_domain("projects.tsv", row.line, e))?;
        let repo_url = if row.fields[8].is_empty() {
            None
        } else {
            Some(row.fields[8].as_str())
        };
        projects.push(
            Project::new(
                order,
                &row.fields[1],
                &row.fields[2],
                &row.fields[3],
                vis,
                &row.fields[5],
                &row.fields[6],
                &row.fields[7],
                repo_url,
            )
            .map_err(|e| map_domain("projects.tsv", row.line, e))?,
        );
    }

    let study_raw = read_tsv_file(&content_clean, "studies.tsv")?;
    let study_rows = parse_tsv("studies.tsv", &study_raw, STUDY_HEADERS)?;
    let mut studies = Vec::with_capacity(study_rows.len());
    for row in &study_rows {
        let order = parse_u32_field("studies.tsv", row.line, "order", &row.fields[0])?;
        let ft = if row.fields[5].is_empty() {
            None
        } else {
            Some(row.fields[5].as_str())
        };
        let fc = if row.fields[6].is_empty() {
            None
        } else {
            Some(row.fields[6].as_str())
        };
        studies.push(
            Study::new(
                order,
                &row.fields[1],
                &row.fields[2],
                &row.fields[3],
                &row.fields[4],
                ft,
                fc,
            )
            .map_err(|e| map_domain("studies.tsv", row.line, e))?,
        );
    }

    let meas_raw = read_tsv_file(&content_clean, "measurements.tsv")?;
    let meas_rows = parse_tsv("measurements.tsv", &meas_raw, MEASUREMENT_HEADERS)?;
    let mut measurements = Vec::with_capacity(meas_rows.len());
    for row in &meas_rows {
        let order = parse_u32_field("measurements.tsv", row.line, "order", &row.fields[0])?;
        let value = parse_f64_field("measurements.tsv", row.line, "value", &row.fields[4])?;
        measurements.push(
            Measurement::new(
                order,
                &row.fields[1],
                &row.fields[2],
                &row.fields[3],
                value,
                &row.fields[5],
                &row.fields[6],
                &row.fields[7],
                &row.fields[8],
                &row.fields[9],
            )
            .map_err(|e| map_domain("measurements.tsv", row.line, e))?,
        );
    }

    let asset_raw = read_tsv_file(&content_clean, "assets.tsv")?;
    let asset_rows = parse_tsv("assets.tsv", &asset_raw, ASSET_HEADERS)?;
    let mut assets = Vec::with_capacity(asset_rows.len());
    for row in &asset_rows {
        assets.push(
            Asset::new(&row.fields[0], &row.fields[1], &row.fields[2])
                .map_err(|e| map_domain("assets.tsv", row.line, e))?,
        );
    }

    Site::new(meta, nav, projects, studies, measurements, assets)
        .map_err(|e| map_domain("site", 0, e))
}
