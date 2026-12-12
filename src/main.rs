//! Thin CLI entry point for `okfq`.

mod cli;

use std::env;
use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    match cli::run(env::args_os(), &mut stdout, &mut stderr) {
        Ok(code) => code,
        Err(_) => ExitCode::from(cli::EXIT_OPERATIONAL_ERROR),
    }
}
