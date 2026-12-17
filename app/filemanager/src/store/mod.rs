//! The locations of pages of current objects. Each backend implements [`Store`].

pub(crate) mod duckdb;

use std::future::Future;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub use self::duckdb::{DuckDbConfig, DuckDbStore};
use crate::{Cursor, Error, Limit, Page, Params, Record};

/// A bucket the filemanager indexes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bucket {
    /// The bucket's name.
    #[serde(rename = "bucket")]
    pub name: String,
    /// The AWS account that owns the bucket and its S3 Metadata tables.
    pub account: String,
    /// Whether the bucket uses Intelligent-Tiering's archive tiers. If it does, `isArchived` is
    /// unknown for its Intelligent-Tiering objects.
    #[serde(default)]
    pub archive_tiers: bool,
}

/// Answers the Query API.
pub trait Store: Send + Sync {
    /// The page of current objects that match `params`.
    fn page(&self, params: Params) -> impl Future<Output = Result<Page, Error>> + Send;

    /// The buckets the store reads, sorted by name.
    fn buckets(&self) -> Vec<Bucket>;
}

/// The page from rows fetched with one more row than the limit. The extra row only determines
/// whether there is a next page.
pub(crate) fn into_page(mut records: Vec<Record>, limit: Limit) -> Page {
    let limit = limit.get() as usize;
    let next_cursor = if records.len() > limit {
        records.truncate(limit);
        records.last().map(|last| Cursor {
            bucket: last.bucket.clone(),
            key: last.key.clone(),
        })
    } else {
        None
    };

    Page {
        results: records,
        next_cursor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StorageClass;

    fn record(bucket: &str, key: &str) -> Record {
        Record {
            bucket: bucket.into(),
            key: key.into(),
            version_id: None,
            size: 0,
            last_modified: "2026-01-01T00:00:00Z".parse().unwrap(),
            e_tag: "e".into(),
            storage_class: StorageClass::Standard,
            is_archived: Some(false),
            checksum_algorithm: None,
        }
    }

    #[test]
    fn extra_row_means_next_page() {
        let rows = vec![record("a", "1"), record("a", "2"), record("b", "1")];
        let page = into_page(rows, Limit::try_from(2).unwrap());

        assert_eq!(page.results, vec![record("a", "1"), record("a", "2")]);
        assert_eq!(
            page.next_cursor,
            Some(Cursor {
                bucket: "a".into(),
                key: "2".into()
            })
        );
    }

    #[test]
    fn no_extra_row_is_last_page() {
        let rows = vec![record("a", "1"), record("a", "2")];

        assert_eq!(
            into_page(rows.clone(), Limit::try_from(2).unwrap()).next_cursor,
            None
        );
        assert_eq!(
            into_page(vec![], Limit::try_from(2).unwrap()).next_cursor,
            None
        );
    }
}
