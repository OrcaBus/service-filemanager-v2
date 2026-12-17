//! Downloads DuckDB's extensions for the Query API for packaging.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use filemanager::DuckDbStore;

/// Downloads the DuckDB extensions the Query API loads.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// The extension directory to install into.
    directory: PathBuf,
}

fn main() -> ExitCode {
    let args = Args::parse();
    match DuckDbStore::install_extensions(&args.directory) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
