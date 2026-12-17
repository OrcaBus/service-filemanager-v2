//! Error definitions.

/// An error from the Query API.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The parameters are invalid.
    #[error("{0}")]
    InvalidParams(String),
}
