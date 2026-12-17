//! The main filemanager library that other crates depend on.

mod cursor;
mod error;
mod page;
mod params;
mod record;

pub use cursor::Cursor;
pub use error::Error;
pub use params::{Limit, Params};
pub use record::{Page, Record, StorageClass};
