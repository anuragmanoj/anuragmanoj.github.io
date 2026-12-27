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
    match writeln!(stream, "{line}") {
        Ok(()) => stream.flush(),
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

fn ensure_dir_exists(label: &str, path: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("{label} directory is not accessible: {e}"))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{label} directory must not be a symlink"));
    }
    if !meta.is_dir() {
        return Err(format!("{label} path must be a directory"));
    }
    Ok(())
}

fn run(cmd: Command) -> Result<String, String> {
    match cmd {
        Command::Help => Ok(usage_text().to_string()),
        Command::Version => Ok(format!("portfolio-ssg {}", portfolio_ssg::VERSION)),
        Command::Check { input, assets } => {
            ensure_dir_exists("input", &input)?;
            ensure_dir_exists("assets", &assets)?;
            Err("content parsing is not yet enabled in this milestone".into())
        }
        Command::Build {
            input,
            assets,
            output,
        } => {
            ensure_dir_exists("input", &input)?;
            ensure_dir_exists("assets", &assets)?;
            if output == input || output == assets {
                return Err(
                    "output directory must differ from input and assets directories".into(),
                );
            }
            Err("site generation is not yet enabled in this milestone".into())
        }
    }
}

fn main() -> ExitCode {
    match parse_args(env::args_os()) {
        Ok(cmd) => match run(cmd) {
            Ok(msg) => {
                let _ = write_line(io::stdout().lock(), &msg);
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
