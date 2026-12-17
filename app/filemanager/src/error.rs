//! Error definitions.

use std::time::Duration;

/// An error from the Query API.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The parameters are invalid.
    #[error("{0}")]
    InvalidParams(String),
    /// Reading the buckets failed. Any failed buckets are in `buckets` if known.
    #[error("{}", query_message(.buckets))]
    Query {
        buckets: Vec<String>,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The query didn't finish within the query timeout.
    #[error("the query didn't finish within {0:?}")]
    Timeout(Duration),
    /// The store couldn't be set up.
    #[error("{0}")]
    Setup(String),
}

fn query_message(buckets: &[String]) -> String {
    if buckets.is_empty() {
        "failed to read the buckets".to_string()
    } else {
        format!("failed to read {}", buckets.join(", "))
    }
}
