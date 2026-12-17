//! Runs the Query API as a Lambda function, or as a local server outside Lambda.

mod config;

use std::net::SocketAddr;
use std::process::ExitCode;

use clap::Parser;
use filemanager::{DuckDbStore, router};
use tokio::net::TcpListener;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use crate::config::{Args, Defaults};

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = match Args::parse().into_config(Defaults::from_environment()) {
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

    let result = tokio::runtime::Runtime::new()
        .and_then(|runtime| runtime.block_on(serve(config.address, store)));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            error!(%error, "serving failed");
            ExitCode::FAILURE
        }
    }
}

/// Serves the Query API until Ctrl-C.
async fn serve(address: SocketAddr, store: DuckDbStore) -> std::io::Result<()> {
    let listener = TcpListener::bind(address).await?;
    info!(%address, "listening");
    axum::serve(listener, router(store))
        .with_graceful_shutdown(shutdown())
        .await
}

async fn shutdown() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        error!(%error, "listening for Ctrl-C failed");
    }
}
