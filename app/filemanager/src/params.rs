//! A module for the Query API parameters.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, de};
use utoipa::IntoParams;

use crate::{Cursor, Error, KeyFilter, StorageClass};

/// The parameters of `GET /api/v1/s3`.
///
/// Attribute filters apply to each key's current version only.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct Params {
    /// The buckets to search. Empty means every bucket.
    #[serde(default, rename = "bucket")]
    pub buckets: Vec<String>,
    /// The keys to match, either exactly or a prefix or pattern. Empty means any key.
    #[serde(default, deserialize_with = "key_filter")]
    #[param(value_type = Option<String>)]
    pub key: Option<KeyFilter>,
    /// The storage classes to match. Empty means any storage class.
    #[serde(default, rename = "storageClass")]
    pub storage_classes: Vec<StorageClass>,
    /// The smallest size in bytes.
    pub min_size: Option<u64>,
    /// The largest size in bytes.
    pub max_size: Option<u64>,
    /// Modified at or after this time in RFC 3339, e.g. 2026-01-01T00:00:00Z.
    #[serde(default, deserialize_with = "rfc_3339")]
    pub modified_after: Option<DateTime<Utc>>,
    /// Modified before this time in RFC 3339, e.g. 2026-01-01T00:00:00Z.
    #[serde(default, deserialize_with = "rfc_3339")]
    pub modified_before: Option<DateTime<Utc>>,
    /// The maximum objects to return in a page.
    #[serde(default)]
    #[param(value_type = Option<u32>, minimum = 1, maximum = 1000, default = 1000)]
    pub limit: Limit,
    /// The previous page's `nextCursor` which is used to get the next page.
    #[param(value_type = Option<String>)]
    pub cursor: Option<Cursor>,
}

impl Params {
    /// Reads and checks the parameters from a URL's query string, without the `?`.
    pub fn from_query(query: &str) -> Result<Self, Error> {
        let deserializer = serde_html_form::Deserializer::from_bytes(query.as_bytes());
        let params: Self = serde_path_to_error::deserialize(deserializer).map_err(|error| {
            // The path is the parameter's name or empty for an error to do with the whole query.
            let message = match error.path().iter().next() {
                Some(_) => format!("{}: {}", error.path(), error.inner()),
                None => error.inner().to_string(),
            };
            Error::InvalidParams(message)
        })?;
        params.check()?;
        Ok(params)
    }

    /// Checks validly parsing calls but ones that semantically don't make sense.
    fn check(&self) -> Result<(), Error> {
        let invalid = |message: String| Err(Error::InvalidParams(message));

        if let Some(StorageClass::Other(name)) = self
            .storage_classes
            .iter()
            .find(|class| matches!(class, StorageClass::Other(_)))
        {
            return invalid(format!("storageClass: unknown storage class {name}"));
        }
        if let (Some(min), Some(max)) = (self.min_size, self.max_size)
            && min > max
        {
            return invalid(format!("minSize: {min} is larger than maxSize ({max})"));
        }
        if let (Some(after), Some(before)) = (self.modified_after, self.modified_before)
            && after >= before
        {
            return invalid("modifiedAfter: must be earlier than modifiedBefore".to_string());
        }
        Ok(())
    }
}

fn key_filter<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<KeyFilter>, D::Error> {
    let glob = String::deserialize(deserializer)?;
    if glob.is_empty() {
        return Ok(None);
    }

    KeyFilter::parse(&glob).map(Some).map_err(de::Error::custom)
}

fn rfc_3339<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<DateTime<Utc>>, D::Error> {
    let time = String::deserialize(deserializer)?;
    DateTime::parse_from_rfc3339(&time)
        .map(|time| Some(time.to_utc()))
        .map_err(|_| de::Error::custom("expected an RFC 3339 time, such as 2026-01-01T00:00:00Z"))
}

/// The maximum objects to return in a page from 1 to 1000. 1000 is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "u32")]
pub struct Limit(u32);

impl Limit {
    pub const MAX: u32 = 1000;

    pub fn get(self) -> u32 {
        self.0
    }
}

impl Default for Limit {
    fn default() -> Self {
        Self(Self::MAX)
    }
}

impl TryFrom<u32> for Limit {
    type Error = String;

    fn try_from(limit: u32) -> Result<Self, Self::Error> {
        if (1..=Self::MAX).contains(&limit) {
            Ok(Self(limit))
        } else {
            Err(format!("must be from {} to {}", 1, Self::MAX))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(rfc_3339: &str) -> DateTime<Utc> {
        rfc_3339.parse().unwrap()
    }

    fn assert_invalid(query: &str) {
        let result = Params::from_query(query);

        assert!(matches!(result, Err(Error::InvalidParams(_))));
    }

    #[test]
    fn empty_is_all() {
        let params = Params::from_query("").unwrap();

        assert_eq!(params, Params::default());
        assert_eq!(params.limit.get(), 1000);
    }

    #[test]
    fn reads_every_parameter() {
        let cursor = Cursor {
            bucket: "bucket-b".into(),
            key: "a/b c+d.bam".into(),
        };
        let query = format!(
            "bucket=bucket-a&bucket=bucket-b&key=a%2Fb%20c%2Bd*&storageClass=GLACIER\
             &storageClass=DEEP_ARCHIVE&minSize=1&maxSize=2&modifiedAfter=2026-01-01T00:00:00Z\
             &modifiedBefore=2026-02-01T10:00:00%2B10:00&limit=10&cursor={}",
            cursor.encode()
        );

        assert_eq!(
            Params::from_query(&query).unwrap(),
            Params {
                buckets: vec!["bucket-a".into(), "bucket-b".into()],
                key: Some(KeyFilter::Prefix("a/b c+d".into())),
                storage_classes: vec![StorageClass::Glacier, StorageClass::DeepArchive],
                min_size: Some(1),
                max_size: Some(2),
                modified_after: Some(time("2026-01-01T00:00:00Z")),
                modified_before: Some(time("2026-02-01T00:00:00Z")),
                limit: Limit(10),
                cursor: Some(cursor),
            }
        );
    }

    #[test]
    fn bucket_as_list() {
        let params = Params::from_query("bucket=bucket-a").unwrap();

        assert_eq!(params.buckets, vec!["bucket-a".to_string()]);
    }

    #[test]
    fn limit_from_1_to_1000() {
        assert_eq!(Params::from_query("limit=1").unwrap().limit.get(), 1);
        assert_eq!(Params::from_query("limit=1000").unwrap().limit.get(), 1000);
        for limit in ["0", "1001", "-1"] {
            assert_invalid(&format!("limit={limit}"));
        }
    }

    #[test]
    fn unknown_parameters_are_invalid() {
        assert_invalid("buckets=bucket-a");
    }

    #[test]
    fn unknown_storage_classes_are_invalid() {
        assert_invalid("storageClass=STANDARD&storageClass=GLACIR");
    }

    #[test]
    fn values_that_dont_parse_are_invalid() {
        for query in [
            "minSize=ten",
            "maxSize=-1",
            "limit=ten",
            "modifiedAfter=2026-01-01",
            // Without an offset.
            "modifiedAfter=2026-01-01T00:00:00",
            // `+` that wasn't sent as `%2B`.
            "modifiedAfter=2026-01-01T10:00:00+10:00",
        ] {
            assert_invalid(query);
        }
    }

    #[test]
    fn key_is_glob() {
        assert_eq!(
            Params::from_query("key=a%2F*.bam").unwrap().key,
            Some(KeyFilter::parse("a/*.bam").unwrap())
        );
        assert_eq!(Params::from_query("key=").unwrap().key, None);
        assert_invalid("key=a%5Cb");
    }

    #[test]
    fn single_parameters_cant_repeat() {
        assert_invalid("key=a&key=b");
    }

    #[test]
    fn empty_ranges_are_invalid() {
        assert!(Params::from_query("minSize=5&maxSize=5").is_ok());
        assert_invalid("minSize=6&maxSize=5");
        assert_invalid("modifiedAfter=2026-01-01T00:00:00Z&modifiedBefore=2026-01-01T00:00:00Z");
    }

    #[test]
    fn malformed_cursors() {
        assert_invalid("cursor=notacursor");
    }
}
