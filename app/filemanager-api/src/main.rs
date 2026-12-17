//! Runs the Query API as a Lambda function, or as a local server outside Lambda.

mod config;
mod lambda;

use std::error::Error;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use filemanager::{DuckDbStore, router};
use tokio::net::TcpListener;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use crate::config::{Args, Defaults, Mode};

fn main() -> ExitCode {
    let defaults = Defaults::from_environment();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        // CloudWatch shows colour codes as text.
        .with_ansi(defaults.lambda.is_none())
        .init();

    let config = match Args::parse().into_config(defaults) {
        Ok(config) => config,
        Err(message) => {
            error!("{message}");
            return ExitCode::FAILURE;
        }
    };

    info!(
        buckets = config.buckets.len(),
        "connecting to the inventory tables"
    );
    let store = match DuckDbStore::connect(&config.duckdb, config.buckets) {
        Ok(store) => store,
        Err(error) => {
            error!(%error, "setting up failed");
            return ExitCode::FAILURE;
        }
    };

    let result: Result<(), Box<dyn Error + Send + Sync>> = tokio::runtime::Runtime::new()
        .map_err(Into::into)
        .and_then(|runtime| match config.mode {
            Mode::Server(address) => runtime
                .block_on(serve(address, store, config.query_timeout))
                .map_err(Into::into),
            Mode::Lambda => runtime.block_on(lambda::run(store, config.query_timeout)),
        });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            error!(%error, "serving failed");
            ExitCode::FAILURE
        }
    }
}

/// Serves the Query API until Ctrl-C.
async fn serve(
    address: SocketAddr,
    store: DuckDbStore,
    query_timeout: Duration,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(address).await?;
    info!(%address, "listening");
    axum::serve(listener, router(store, query_timeout))
        .with_graceful_shutdown(shutdown())
        .await
}

async fn shutdown() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        error!(%error, "listening for Ctrl-C failed");
    }
}
