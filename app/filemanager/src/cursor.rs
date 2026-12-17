//! A paging cursor implementation for the filemanager api.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::Error;

/// The cursor, which itself contains the last object of a page. The next page starts after it in
/// bucket and then key order. The cursor is an opaque base64url which callers of the API should not
/// modify.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cursor {
    pub bucket: String,
    pub key: String,
}

impl Cursor {
    /// Encode the cursor as an opaque string the caller sees.
    pub fn encode(&self) -> String {
        let json = serde_json::to_vec(&(&self.bucket, &self.key))
            .expect("strings should always serialize");
        URL_SAFE_NO_PAD.encode(json)
    }

    /// Decode the cursor string.
    pub fn decode(cursor: &str) -> Result<Self, Error> {
        let malformed = || Error::InvalidParams("invalid cursor".to_string());
        let json = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| malformed())?;
        let (bucket, key) = serde_json::from_slice(&json).map_err(|_| malformed())?;

        Ok(Self { bucket, key })
    }
}

impl Serialize for Cursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.encode())
    }
}

impl<'de> Deserialize<'de> for Cursor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let cursor = String::deserialize(deserializer)?;
        Self::decode(&cursor).map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn cursor(key: &str) -> Cursor {
        Cursor {
            bucket: "bucket-a".into(),
            key: key.into(),
        }
    }

    #[test]
    fn url_safe_encoding() {
        for key in [
            "a/b.bam",
            "",
            "/leading-slash",
            " +%20?*\\\"'],",
            &"x".repeat(1024),
        ] {
            let cursor = cursor(key);
            let encoded = cursor.encode();

            assert!(
                encoded
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
            );
            assert_eq!(Cursor::decode(&encoded).unwrap(), cursor);
        }
    }

    #[test]
    fn serialize_deserialize() {
        let cursor = cursor("a/b.bam");

        assert_eq!(
            serde_json::to_value(&cursor).unwrap(),
            json!(cursor.encode())
        );
        assert_eq!(
            serde_json::from_value::<Cursor>(json!(cursor.encode())).unwrap(),
            cursor
        );
    }

    #[test]
    fn invalid_cursor() {
        for invalid in [
            "abcd",
            &URL_SAFE_NO_PAD.encode("bucket-a/a/b.bam"),
            &URL_SAFE_NO_PAD.encode(r#"{"bucket":"bucket-a","key":"a"}"#),
            &URL_SAFE_NO_PAD.encode(r#"["bucket-a"]"#),
            &URL_SAFE_NO_PAD.encode(r#"["bucket-a", 1]"#),
            &URL_SAFE_NO_PAD.encode(r#"["bucket-a", "a", "b"]"#),
        ] {
            let error = Cursor::decode(invalid).unwrap_err();
            assert!(matches!(&error, Error::InvalidParams(_)));
        }
    }
}
