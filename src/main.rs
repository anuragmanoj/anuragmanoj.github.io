#![forbid(unsafe_code)]

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Build {
        input: PathBuf,
        assets: PathBuf,
        output: PathBuf,
    },
    Check {
        input: PathBuf,
        assets: PathBuf,
    },
    Help,
    Version,
}

#[derive(Debug)]
struct CliError(String);

fn write_line(mut stream: impl Write, line: &str) -> io::Result<()> {
    match writeln!(stream, "{line}").and_then(|()| stream.flush()) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(err),
    }
}

fn usage_text() -> &'static str {
    "Usage:\n  portfolio-ssg build [--input <dir>] [--assets <dir>] [--output <dir>]\n  portfolio-ssg check [--input <dir>] [--assets <dir>]\n  portfolio-ssg --help | --version"
}

fn take_path_value(
    flag: &str,
    slot: &mut Option<PathBuf>,
    iter: &mut impl Iterator<Item = OsString>,
) -> Result<(), CliError> {
    if slot.is_some() {
        return Err(CliError(format!("duplicate flag: {flag}")));
    }
    let val = iter
        .next()
        .ok_or_else(|| CliError(format!("missing value for {flag}")))?;
    if val.is_empty() {
        return Err(CliError(format!("empty path for {flag}")));
    }
    if matches!(
        val.to_str(),
        Some("--input" | "--assets" | "--output" | "--help" | "-h" | "--version" | "-V")
    ) {
        return Err(CliError(format!("missing path value for {flag}")));
    }
    *slot = Some(PathBuf::from(val));
    Ok(())
}

fn parse_args<I>(args: I) -> Result<Command, CliError>
where
    I: IntoIterator<Item = OsString>,
{
    let mut iter = args.into_iter();
    let _program = iter.next();
    let Some(first) = iter.next() else {
        return Err(CliError(
            "missing subcommand (expected build or check)".into(),
        ));
    };
    let Some(cmd) = first.to_str() else {
        return Err(CliError("subcommand must be valid UTF-8".into()));
    };

    match cmd {
        "-h" | "--help" => {
            if iter.next().is_some() {
                return Err(CliError("unexpected extra argument after --help".into()));
            }
            Ok(Command::Help)
        }
        "-V" | "--version" => {
            if iter.next().is_some() {
                return Err(CliError("unexpected extra argument after --version".into()));
            }
            Ok(Command::Version)
        }
        "build" | "check" => {
            let is_build = cmd == "build";
            let mut input: Option<PathBuf> = None;
            let mut assets: Option<PathBuf> = None;
            let mut output: Option<PathBuf> = None;
            while let Some(arg) = iter.next() {
                let Some(flag) = arg.to_str() else {
                    return Err(CliError("flags must be valid UTF-8".into()));
                };
                match flag {
                    "--input" => take_path_value("--input", &mut input, &mut iter)?,
                    "--assets" => take_path_value("--assets", &mut assets, &mut iter)?,
                    "--output" if is_build => take_path_value("--output", &mut output, &mut iter)?,
                    "-h" | "--help" => return Ok(Command::Help),
                    other => return Err(CliError(format!("unknown argument: {other}"))),
                }
            }
            let input = input.unwrap_or_else(|| PathBuf::from("content"));
            let assets = assets.unwrap_or_else(|| PathBuf::from("assets"));
            if is_build {
                Ok(Command::Build {
                    input,
                    assets,
                    output: output.unwrap_or_else(|| PathBuf::from("dist")),
                })
            } else {
                Ok(Command::Check { input, assets })
            }
        }
        other => Err(CliError(format!("unknown subcommand: {other}"))),
    }
}

fn is_macos_root_alias(path: &Path) -> bool {
    cfg!(target_os = "macos") && (path == Path::new("/tmp") || path == Path::new("/var"))
}

fn check_no_symlinks(label: &str, path: &Path) -> Result<(), String> {
    let mut cur = PathBuf::new();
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
        if let Ok(meta) = std::fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{label} path must not traverse or target a symlink"
                ));
            }
        }
    }
    Ok(())
}

fn ensure_dir_exists(label: &str, path: &Path) -> Result<PathBuf, String> {
    check_no_symlinks(label, path)?;
    let canonical = std::fs::canonicalize(path)
        .map_err(|e| format!("{label} directory is not accessible: {e}"))?;
    let meta = std::fs::metadata(&canonical)
        .map_err(|e| format!("{label} directory is not accessible: {e}"))?;
    if !meta.is_dir() {
        return Err(format!("{label} path must be a directory"));
    }
    Ok(canonical)
}

fn resolve_target_path(path: &Path) -> Result<PathBuf, String> {
    check_no_symlinks("output", path)?;
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("failed to read working directory: {e}"))?
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other),
        }
    }
    let mut suffix = Vec::new();
    let mut probe = normalized.as_path();
    while !probe.exists() {
        let Some(name) = probe.file_name() else {
            break;
        };
        suffix.push(name.to_os_string());
        let Some(parent) = probe.parent() else {
            break;
        };
        probe = parent;
    }
    let mut resolved = std::fs::canonicalize(probe)
        .map_err(|e| format!("output ancestor is not accessible: {e}"))?;
    for part in suffix.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

fn run(cmd: Command) -> Result<String, String> {
    match cmd {
        Command::Help => Ok(usage_text().to_string()),
        Command::Version => Ok(format!("portfolio-ssg {}", portfolio_ssg::VERSION)),
        Command::Check { input, assets } => {
            let input_canon = ensure_dir_exists("input", &input)?;
            let assets_canon = ensure_dir_exists("assets", &assets)?;
            let site = portfolio_ssg::parse::load_site(&input_canon).map_err(|e| e.to_string())?;
            let index =
                portfolio_ssg::routes::RouteIndex::build(&site).map_err(|e| e.to_string())?;
            for asset in site.assets() {
                let Some(rel) = asset.path().strip_prefix("assets/") else {
                    return Err(format!(
                        "asset path must start with assets/: {}",
                        asset.path()
                    ));
                };
                let full = assets_canon.join(rel);
                check_no_symlinks("asset", &full)?;
                if !full.is_file() {
                    return Err(format!("missing declared asset file: {}", asset.path()));
                }
                let meta = std::fs::metadata(&full)
                    .map_err(|e| format!("failed to inspect asset {}: {e}", asset.path()))?;
                if meta.len() > portfolio_ssg::output::MAX_ASSET_BYTES {
                    return Err(format!(
                        "asset {} exceeds maximum size of {} bytes",
                        asset.path(),
                        portfolio_ssg::output::MAX_ASSET_BYTES
                    ));
                }
            }
            Ok(format!(
                "ok: {} projects, {} studies, {} measurements, {} routes",
                site.projects().len(),
                site.studies().len(),
                site.measurements().len(),
                index.entries().count()
            ))
        }
        Command::Build {
            input,
            assets,
            output,
        } => {
            let input_canon = ensure_dir_exists("input", &input)?;
            let assets_canon = ensure_dir_exists("assets", &assets)?;
            let output_canon = resolve_target_path(&output)?;
            if output_canon == input_canon
                || output_canon == assets_canon
                || input_canon.starts_with(&output_canon)
                || assets_canon.starts_with(&output_canon)
            {
                return Err(
                    "output directory must not alias or contain input or assets directories".into(),
                );
            }
            let report =
                portfolio_ssg::output::build_site(&input_canon, &assets_canon, &output_canon)
                    .map_err(|e| e.to_string())?;
            Ok(format!(
                "built: {} pages, {} assets, {} charts ({} bytes)",
                report.pages_written,
                report.assets_written,
                report.charts_written,
                report.total_bytes
            ))
        }
    }
}

fn main() -> ExitCode {
    match parse_args(env::args_os()) {
        Ok(cmd) => match run(cmd) {
            Ok(msg) => {
                if let Err(err) = write_line(io::stdout().lock(), &msg) {
                    let _ =
                        write_line(io::stderr().lock(), &format!("error: stdout failed: {err}"));
                    return ExitCode::from(1);
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                let _ = write_line(io::stderr().lock(), &format!("error: {err}"));
                ExitCode::from(1)
            }
        },
        Err(CliError(msg)) => {
            let _ = write_line(io::stderr().lock(), &format!("error: {msg}"));
            let _ = write_line(io::stderr().lock(), usage_text());
            ExitCode::from(2)
        }
    }
}
