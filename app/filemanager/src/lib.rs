//! The main filemanager library that other crates depend on.

mod cursor;
mod error;
mod key;
mod params;
mod record;
mod routes;
mod store;

pub use cursor::Cursor;
pub use error::Error;
pub use key::{KeyFilter, KeyPattern};
pub use params::{Limit, Params};
pub use record::{Page, Record, StorageClass};
pub use routes::router;
pub use store::{Bucket, DuckDbConfig, DuckDbStore, Store};
