//! The `knar` command line.

use std::process::ExitCode;

use clap::Parser;

/// A fast Python linter for cleaner control flow, written in Rust.
#[derive(Debug, Parser)]
#[command(name = "knar", version, about)]
struct Cli {}

fn main() -> ExitCode {
    let _cli = Cli::parse();
    ExitCode::SUCCESS
}
