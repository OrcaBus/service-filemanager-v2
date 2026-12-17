//! A module for the results of the Query API.

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa::openapi::RefOr;
use utoipa::openapi::schema::{ObjectBuilder, Schema, Type};

use crate::Cursor;

/// A current object record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub bucket: String,
    pub key: String,
    /// The current version's ID, or `null` if S3 Metadata has none.
    pub version_id: Option<String>,
    /// The size in bytes.
    pub size: u64,
    /// When the object was last modified, in UTC.
    pub last_modified: DateTime<Utc>,
    pub e_tag: String,
    pub storage_class: StorageClass,
    /// Whether the object must be restored before it can be read, `true` for GLACIER and
    /// DEEP_ARCHIVE, `null` for INTELLIGENT_TIERING in buckets that use its archive tiers, and
    /// `false` otherwise.
    pub is_archived: Option<bool>,
    /// The algorithm of the object's checksum, or `null` if it has none.
    pub checksum_algorithm: Option<String>,
}

/// The page of results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// Results ordered by bucket and then by key.
    pub results: Vec<Record>,
    /// The next cursor to pass to get the next page, or `null` if this is the last page.
    #[schema(value_type = Option<String>)]
    pub next_cursor: Option<Cursor>,
}

/// An S3 storage class.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum StorageClass {
    Standard,
    ReducedRedundancy,
    StandardIa,
    OnezoneIa,
    IntelligentTiering,
    Glacier,
    DeepArchive,
    Outposts,
    GlacierIr,
    Snow,
    ExpressOnezone,
    /// This can occur under AWS rules but it can never be used as a filter.
    Other(String),
}

impl StorageClass {
    /// The name of the class.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Standard => "STANDARD",
            Self::ReducedRedundancy => "REDUCED_REDUNDANCY",
            Self::StandardIa => "STANDARD_IA",
            Self::OnezoneIa => "ONEZONE_IA",
            Self::IntelligentTiering => "INTELLIGENT_TIERING",
            Self::Glacier => "GLACIER",
            Self::DeepArchive => "DEEP_ARCHIVE",
            Self::Outposts => "OUTPOSTS",
            Self::GlacierIr => "GLACIER_IR",
            Self::Snow => "SNOW",
            Self::ExpressOnezone => "EXPRESS_ONEZONE",
            Self::Other(name) => name,
        }
    }

    /// Whether an object in this class must be restored before it can be read. The inventory
    /// doesn't specify for Intelligent-Tiering objects if it's archived so this is unknown if set.
    pub fn is_archived(&self, archive_tiers: bool) -> Option<bool> {
        match self {
            Self::Glacier | Self::DeepArchive => Some(true),
            Self::IntelligentTiering if archive_tiers => None,
            _ => Some(false),
        }
    }
}

impl StorageClass {
    /// Every class this version knows.
    const KNOWN: [StorageClass; 11] = [
        Self::Standard,
        Self::ReducedRedundancy,
        Self::StandardIa,
        Self::OnezoneIa,
        Self::IntelligentTiering,
        Self::Glacier,
        Self::DeepArchive,
        Self::Outposts,
        Self::GlacierIr,
        Self::Snow,
        Self::ExpressOnezone,
    ];
}

impl utoipa::PartialSchema for StorageClass {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(Type::String)
            .enum_values(Some(Self::KNOWN.iter().map(StorageClass::as_str)))
            .description(Some("An S3 storage class."))
            .into()
    }
}

impl ToSchema for StorageClass {}

impl From<String> for StorageClass {
    fn from(name: String) -> Self {
        match name.as_str() {
            "STANDARD" => Self::Standard,
            "REDUCED_REDUNDANCY" => Self::ReducedRedundancy,
            "STANDARD_IA" => Self::StandardIa,
            "ONEZONE_IA" => Self::OnezoneIa,
            "INTELLIGENT_TIERING" => Self::IntelligentTiering,
            "GLACIER" => Self::Glacier,
            "DEEP_ARCHIVE" => Self::DeepArchive,
            "OUTPOSTS" => Self::Outposts,
            "GLACIER_IR" => Self::GlacierIr,
            "SNOW" => Self::Snow,
            "EXPRESS_ONEZONE" => Self::ExpressOnezone,
            _ => Self::Other(name),
        }
    }
}

impl From<StorageClass> for String {
    fn from(class: StorageClass) -> Self {
        match class {
            StorageClass::Other(name) => name,
            known => known.as_str().to_string(),
        }
    }
}

impl fmt::Display for StorageClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const KNOWN: [&str; 11] = [
        "STANDARD",
        "REDUCED_REDUNDANCY",
        "STANDARD_IA",
        "ONEZONE_IA",
        "INTELLIGENT_TIERING",
        "GLACIER",
        "DEEP_ARCHIVE",
        "OUTPOSTS",
        "GLACIER_IR",
        "SNOW",
        "EXPRESS_ONEZONE",
    ];

    fn record() -> Record {
        Record {
            bucket: "bucket-a".into(),
            key: "a/b.bam".into(),
            version_id: Some("v1".into()),
            size: 12,
            last_modified: "2026-01-02T03:04:05Z".parse().unwrap(),
            e_tag: "\"abc\"".into(),
            storage_class: StorageClass::DeepArchive,
            is_archived: Some(true),
            checksum_algorithm: Some("CRC64NVME".into()),
        }
    }

    #[test]
    fn record_is_camel_case() {
        assert_eq!(
            serde_json::to_value(record()).unwrap(),
            json!({
                "bucket": "bucket-a",
                "key": "a/b.bam",
                "versionId": "v1",
                "size": 12,
                "lastModified": "2026-01-02T03:04:05Z",
                "eTag": "\"abc\"",
                "storageClass": "DEEP_ARCHIVE",
                "isArchived": true,
                "checksumAlgorithm": "CRC64NVME",
            })
        );
    }

    #[test]
    fn record_keeps_nulls() {
        let record = Record {
            version_id: None,
            is_archived: None,
            checksum_algorithm: None,
            ..record()
        };
        let value = serde_json::to_value(record).unwrap();

        assert_eq!(value["versionId"], json!(null));
        assert_eq!(value["isArchived"], json!(null));
        assert_eq!(value["checksumAlgorithm"], json!(null));
    }

    #[test]
    fn last_modified_is_rfc_3339() {
        let record = Record {
            last_modified: "2026-01-02T13:04:05.250+10:00".parse().unwrap(),
            ..record()
        };

        assert_eq!(
            serde_json::to_value(record).unwrap()["lastModified"],
            json!("2026-01-02T03:04:05.250Z")
        );
    }

    #[test]
    fn page_has_results_and_cursor() {
        let page = Page {
            results: vec![],
            next_cursor: None,
        };

        assert_eq!(
            serde_json::to_value(page).unwrap(),
            json!({"results": [], "nextCursor": null})
        );
    }

    #[test]
    fn storage_class_names() {
        for name in KNOWN {
            let class = StorageClass::from(name.to_string());

            assert!(!matches!(class, StorageClass::Other(_)), "{name}");
            assert_eq!(class.as_str(), name);
            assert_eq!(String::from(class), name);
        }
    }

    #[test]
    fn unknown_storage_class() {
        let class: StorageClass = serde_json::from_value(json!("FSX_OPENZFS")).unwrap();

        assert_eq!(class, StorageClass::Other("FSX_OPENZFS".into()));
        assert_eq!(serde_json::to_value(class).unwrap(), json!("FSX_OPENZFS"));
    }

    #[test]
    fn is_archived() {
        for name in KNOWN {
            let class = StorageClass::from(name.to_string());
            let expected = match name {
                "GLACIER" | "DEEP_ARCHIVE" => Some(true),
                _ => Some(false),
            };

            assert_eq!(class.is_archived(false), expected, "{name}");
            if class != StorageClass::IntelligentTiering {
                assert_eq!(class.is_archived(true), expected);
            }
        }
        assert_eq!(StorageClass::IntelligentTiering.is_archived(true), None);
        assert_eq!(
            StorageClass::Other("NEW".into()).is_archived(true),
            Some(false)
        );
    }
}
