//! The `knar` command line.

mod args;
mod check;
mod printer;
mod rule;

use std::process::ExitCode;

use clap::Parser;

use crate::args::{Cli, Command};
use crate::check::Status;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Check(args) => check::check(&args),
        Command::Rule(args) => rule::rule(&args).map(|()| Status::Clean),
        Command::Rules(args) => rule::rules(&args).map(|()| Status::Clean),
    };
    match result {
        Ok(status) => status.into(),
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::from(2)
        }
    }
}
