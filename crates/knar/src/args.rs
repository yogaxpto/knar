//! The command line arguments.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use knar_linter::{PythonVersion, Rule};

/// A fast Python linter for cleaner control flow, written in Rust.
#[derive(Debug, Parser)]
#[command(name = "knar", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check Python files for violations.
    Check(CheckArgs),
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Files or directories to check (default: the current directory).
    pub paths: Vec<PathBuf>,

    /// The format of the report.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub output_format: OutputFormat,

    /// The Python version to target, e.g. `py310`. Beats the config's `target-version`, then the
    /// lower bound of `requires-python`, then `py310`.
    #[arg(long, value_enum)]
    pub target_version: Option<TargetVersion>,

    /// Apply the safe fixes and write the files.
    #[arg(long)]
    pub fix: bool,

    /// Also apply the fixes that may change behaviour (with `--fix` or `--diff`).
    #[arg(long)]
    pub unsafe_fixes: bool,

    /// Print the fixes as a unified diff and write nothing (wins over `--fix`).
    #[arg(long)]
    pub diff: bool,

    /// Rules or prefixes to enable, comma-separated; replaces the config's `select`.
    #[arg(long, value_delimiter = ',', value_name = "RULE_CODE", value_parser = parse_selector)]
    pub select: Option<Vec<String>>,

    /// Rules or prefixes to disable, comma-separated; adds to the config's `ignore`.
    #[arg(long, value_delimiter = ',', value_name = "RULE_CODE", value_parser = parse_selector)]
    pub ignore: Vec<String>,

    /// Rules or prefixes to enable on top of the selection, comma-separated.
    #[arg(long, value_delimiter = ',', value_name = "RULE_CODE", value_parser = parse_selector)]
    pub extend_select: Vec<String>,

    /// Skip named files that the config's `exclude`, `.gitignore` or hidden paths would skip.
    #[arg(long)]
    pub force_exclude: bool,
}

/// A rule selector: `ALL`, a rule code or a prefix of one.
fn parse_selector(value: &str) -> Result<String, String> {
    if Rule::matching(value).is_empty() {
        Err(format!("unknown rule selector `{value}`"))
    } else {
        Ok(value.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

/// The values `--target-version` accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TargetVersion {
    Py37,
    Py38,
    Py39,
    Py310,
    Py311,
    Py312,
    Py313,
    Py314,
}

impl From<TargetVersion> for PythonVersion {
    fn from(version: TargetVersion) -> Self {
        match version {
            TargetVersion::Py37 => PythonVersion::PY37,
            TargetVersion::Py38 => PythonVersion::PY38,
            TargetVersion::Py39 => PythonVersion::PY39,
            TargetVersion::Py310 => PythonVersion::PY310,
            TargetVersion::Py311 => PythonVersion::PY311,
            TargetVersion::Py312 => PythonVersion::PY312,
            TargetVersion::Py313 => PythonVersion::PY313,
            TargetVersion::Py314 => PythonVersion::PY314,
        }
    }
}
