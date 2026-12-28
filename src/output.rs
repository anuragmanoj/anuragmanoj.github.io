#![forbid(unsafe_code)]

//! Buffered staging directory writer, graph verification, and atomic publication.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Read, Write};
#[cfg(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64")
    )
))]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::validate_relative_asset_path;
use crate::parse::{load_site, ParseError};
use crate::render::{render_all_pages, ChartPlacement};
use crate::routes::{RouteError, RouteIndex};
use crate::svg::build_site_charts;

/// Upper bound on any single static asset file copied into output (16 MiB).
pub const MAX_ASSET_BYTES: u64 = 16 * 1024 * 1024;

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Summary returned after successful staged publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildReport {
    pub pages_written: usize,
    pub assets_written: usize,
    pub charts_written: usize,
    pub total_bytes: usize,
}

/// Errors returned during site rendering, verification, staging, or publication.
#[derive(Debug)]
pub enum OutputError {
    Parse(ParseError),
    Route(RouteError),
    Asset {
        path: String,
        detail: String,
    },
    SymlinkRejected {
        path: String,
    },
    Io {
        context: &'static str,
        detail: String,
    },
}

impl fmt::Display for OutputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(e) => write!(f, "{e}"),
            Self::Route(e) => write!(f, "{e}"),
            Self::Asset { path, detail } => write!(f, "asset `{path}`: {detail}"),
            Self::SymlinkRejected { path } => write!(f, "symlink rejected: `{path}`"),
            Self::Io { context, detail } => write!(f, "{context}: {detail}"),
        }
    }
}

impl Error for OutputError {}

impl From<ParseError> for OutputError {
    fn from(err: ParseError) -> Self {
        Self::Parse(err)
    }
}

impl From<RouteError> for OutputError {
    fn from(err: RouteError) -> Self {
        Self::Route(err)
    }
}

/// Reads a validated static asset file under `assets_dir`, rejecting traversal, symlinks, and oversized files.
pub fn read_asset_bytes(assets_dir: &Path, asset_path: &str) -> Result<Vec<u8>, OutputError> {
    let assets_clean = normalize_no_trailing_slash(assets_dir);
    let root_meta = fs::symlink_metadata(&assets_clean).map_err(|e| OutputError::Asset {
        path: asset_path.to_string(),
        detail: e.to_string(),
    })?;
    if root_meta.file_type().is_symlink() {
        return Err(OutputError::SymlinkRejected {
            path: assets_clean.display().to_string(),
        });
    }
    if !root_meta.is_dir() {
        return Err(OutputError::Asset {
            path: asset_path.to_string(),
            detail: "assets root is not a directory".to_string(),
        });
    }
    validate_relative_asset_path(asset_path).map_err(|e| OutputError::Asset {
        path: asset_path.to_string(),
        detail: e.to_string(),
    })?;
    let Some(rel) = asset_path.strip_prefix("assets/") else {
        return Err(OutputError::Asset {
            path: asset_path.to_string(),
            detail: "must start with `assets/`".to_string(),
        });
    };
    if rel.is_empty() {
        return Err(OutputError::Asset {
            path: asset_path.to_string(),
            detail: "missing relative asset path".to_string(),
        });
    }
    let mut cur = assets_clean;
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains('\\') {
            return Err(OutputError::Asset {
                path: asset_path.to_string(),
                detail: "disallowed path segment in asset path".to_string(),
            });
        }
        cur.push(seg);
        let meta = fs::symlink_metadata(&cur).map_err(|e| OutputError::Asset {
            path: asset_path.to_string(),
            detail: e.to_string(),
        })?;
        if meta.file_type().is_symlink() {
            return Err(OutputError::SymlinkRejected {
                path: asset_path.to_string(),
            });
        }
    }

    let leaf_meta = fs::symlink_metadata(&cur).map_err(|e| OutputError::Asset {
        path: asset_path.to_string(),
        detail: e.to_string(),
    })?;
    if !leaf_meta.file_type().is_file() {
        return Err(OutputError::Asset {
            path: asset_path.to_string(),
            detail: "not a regular file".to_string(),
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

    let file = opts.open(&cur).map_err(|e| {
        if matches!(e.raw_os_error(), Some(40 | 62)) {
            OutputError::SymlinkRejected {
                path: asset_path.to_string(),
            }
        } else {
            OutputError::Asset {
                path: asset_path.to_string(),
                detail: e.to_string(),
            }
        }
    })?;
    let meta = file.metadata().map_err(|e| OutputError::Asset {
        path: asset_path.to_string(),
        detail: e.to_string(),
    })?;
    if !meta.is_file() {
        return Err(OutputError::Asset {
            path: asset_path.to_string(),
            detail: "not a regular file".to_string(),
        });
    }
    let mut bytes = Vec::new();
    file.take(MAX_ASSET_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| OutputError::Asset {
            path: asset_path.to_string(),
            detail: e.to_string(),
        })?;
    if (bytes.len() as u64) > MAX_ASSET_BYTES {
        return Err(OutputError::Asset {
            path: asset_path.to_string(),
            detail: format!("exceeds maximum size of {MAX_ASSET_BYTES} bytes"),
        });
    }
    Ok(bytes)
}

fn create_staging_dir(output_dir: &Path) -> Result<PathBuf, OutputError> {
    let parent = output_dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| OutputError::Io {
        context: "creating output parent directory",
        detail: e.to_string(),
    })?;
    let base_name = output_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("site");
    let pid = std::process::id();
    for _ in 0..64 {
        let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{base_name}.staging-{pid}-{seq}"));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(OutputError::Io {
                    context: "creating staging directory",
                    detail: e.to_string(),
                });
            }
        }
    }
    Err(OutputError::Io {
        context: "creating staging directory",
        detail: "could not allocate unique staging directory".to_string(),
    })
}

fn write_staged_file(staging_root: &Path, rel_path: &str, bytes: &[u8]) -> Result<(), OutputError> {
    validate_relative_asset_path(rel_path).map_err(|e| OutputError::Io {
        context: "validating staged output path",
        detail: format!("{rel_path}: {e}"),
    })?;
    let full = staging_root.join(rel_path);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|e| OutputError::Io {
            context: "creating staged subdirectory",
            detail: e.to_string(),
        })?;
    }
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&full)
        .map_err(|e| OutputError::Io {
            context: "creating staged output file",
            detail: format!("{rel_path}: {e}"),
        })?;
    let mut writer = BufWriter::new(file);
    writer.write_all(bytes).map_err(|e| OutputError::Io {
        context: "writing staged output file",
        detail: format!("{rel_path}: {e}"),
    })?;
    writer.flush().map_err(|e| OutputError::Io {
        context: "flushing staged output file",
        detail: format!("{rel_path}: {e}"),
    })
}

fn publish_staging(staging_dir: &Path, output_dir: &Path) -> Result<(), OutputError> {
    match fs::symlink_metadata(output_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(OutputError::SymlinkRejected {
                    path: output_dir.display().to_string(),
                });
            }
            if !meta.is_dir() {
                return Err(OutputError::Io {
                    context: "publishing output directory",
                    detail: "existing output path is not a directory".to_string(),
                });
            }
            let parent = output_dir
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let base_name = output_dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("site");
            let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
            let backup = parent.join(format!(".{base_name}.backup-{}-{seq}", std::process::id()));
            fs::rename(output_dir, &backup).map_err(|e| OutputError::Io {
                context: "rotating previous output directory",
                detail: e.to_string(),
            })?;
            if let Err(err) = fs::rename(staging_dir, output_dir) {
                let rollback_detail = match fs::rename(&backup, output_dir) {
                    Ok(()) => format!("{err} (previous output restored)"),
                    Err(rb_err) => format!(
                        "{err}; rollback from `{}` failed: {rb_err}",
                        backup.display()
                    ),
                };
                return Err(OutputError::Io {
                    context: "promoting staging directory to output",
                    detail: rollback_detail,
                });
            }
            if let Err(cleanup_err) = fs::remove_dir_all(&backup) {
                return Err(OutputError::Io {
                    context: "removing previous output backup",
                    detail: format!("backup retained at `{}`: {cleanup_err}", backup.display()),
                });
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => fs::rename(staging_dir, output_dir)
            .map_err(|err| OutputError::Io {
                context: "promoting staging directory to output",
                detail: err.to_string(),
            }),
        Err(e) => Err(OutputError::Io {
            context: "inspecting output directory",
            detail: e.to_string(),
        }),
    }
}

fn normalize_no_trailing_slash(path: &Path) -> PathBuf {
    path.components().collect()
}

fn build_loaded_site(
    site: &crate::model::Site,
    assets_dir: &Path,
    output_dir: &Path,
    charts: &BTreeMap<String, (ChartPlacement, String)>,
) -> Result<BuildReport, OutputError> {
    let assets_clean = normalize_no_trailing_slash(assets_dir);
    let output_clean = normalize_no_trailing_slash(output_dir);
    let assets_meta = fs::symlink_metadata(&assets_clean).map_err(|e| OutputError::Io {
        context: "inspecting assets directory",
        detail: e.to_string(),
    })?;
    if assets_meta.file_type().is_symlink() {
        return Err(OutputError::SymlinkRejected {
            path: assets_clean.display().to_string(),
        });
    }
    if !assets_meta.is_dir() {
        return Err(OutputError::Io {
            context: "inspecting assets directory",
            detail: "assets path is not a directory".to_string(),
        });
    }

    let index = RouteIndex::build(site)?;

    for (placement, _) in charts.values() {
        let Some(rel) = placement.src.strip_prefix('/') else {
            return Err(OutputError::Asset {
                path: placement.src.clone(),
                detail: "chart route must start with `/`".to_string(),
            });
        };
        validate_relative_asset_path(rel).map_err(|e| OutputError::Asset {
            path: placement.src.clone(),
            detail: e.to_string(),
        })?;
        if index.get(&placement.src).is_none() {
            return Err(OutputError::Asset {
                path: placement.src.clone(),
                detail: "chart route is not registered in RouteIndex".to_string(),
            });
        }
    }

    let chart_meta: BTreeMap<String, ChartPlacement> = charts
        .iter()
        .map(|(k, (placement, _))| (k.clone(), placement.clone()))
        .collect();

    let pages = render_all_pages(site, &index, &chart_meta);

    let mut page_links: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut page_fragments: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for page in &pages {
        page_links.insert(page.route.clone(), page.links.clone());
        page_fragments.insert(page.route.clone(), page.ids.clone());
    }
    index.verify_graph(&page_links, &page_fragments)?;

    let mut asset_payloads: Vec<(String, Vec<u8>)> = Vec::with_capacity(site.assets().len());
    for asset in site.assets() {
        let bytes = read_asset_bytes(&assets_clean, asset.path())?;
        asset_payloads.push((asset.path().to_string(), bytes));
    }

    let staging = create_staging_dir(&output_clean)?;
    let stage_result = (|| -> Result<BuildReport, OutputError> {
        let mut total_bytes = 0usize;
        for page in &pages {
            let b = page.html.as_bytes();
            write_staged_file(&staging, &page.output_rel, b)?;
            total_bytes += b.len();
        }
        for (rel, bytes) in &asset_payloads {
            write_staged_file(&staging, rel, bytes)?;
            total_bytes += bytes.len();
        }
        let mut charts_written = 0usize;
        for (placement, svg_body) in charts.values() {
            let rel = placement.src.trim_start_matches('/');
            let b = svg_body.as_bytes();
            write_staged_file(&staging, rel, b)?;
            total_bytes += b.len();
            charts_written += 1;
        }
        Ok(BuildReport {
            pages_written: pages.len(),
            assets_written: asset_payloads.len(),
            charts_written,
            total_bytes,
        })
    })();

    let report = match stage_result {
        Ok(r) => r,
        Err(err) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(err);
        }
    };

    if let Err(err) = publish_staging(&staging, &output_clean) {
        let _ = fs::remove_dir_all(&staging);
        return Err(err);
    }

    Ok(report)
}

/// Builds, verifies, stages, and publishes the static site with caller-supplied charts.
pub fn build_site_with_charts(
    content_dir: &Path,
    assets_dir: &Path,
    output_dir: &Path,
    charts: &BTreeMap<String, (ChartPlacement, String)>,
) -> Result<BuildReport, OutputError> {
    let site = load_site(content_dir)?;
    build_loaded_site(&site, assets_dir, output_dir, charts)
}

/// Builds, verifies, stages, and publishes the static site with generated SVG charts.
pub fn build_site(
    content_dir: &Path,
    assets_dir: &Path,
    output_dir: &Path,
) -> Result<BuildReport, OutputError> {
    let site = load_site(content_dir)?;
    let charts = build_site_charts(&site);
    build_loaded_site(&site, assets_dir, output_dir, &charts)
}
