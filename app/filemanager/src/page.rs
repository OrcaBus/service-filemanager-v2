//! The page statements which contains SQL statements per page of results over the inventory tables.
//!
//! Each page is a `union all` with a branch per bucket, from the cursor's bucket. A branch filters
//! keys, keeps the latest row per key, drops delete markers, applies the attribute filters, then
//! orders by key with the page's limit.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the store that runs pages isn't written yet")
)]

use chrono::{DateTime, Utc};
use duckdb::Row;
use duckdb::types::{TimeUnit, Value};

use crate::{Cursor, KeyFilter, Limit, Page, Params, Record, StorageClass};

/// The columns in a page.
const COLUMNS: &str =
    "bucket, key, version_id, size, last_modified_date, e_tag, storage_class, checksum_algorithm";

/// A bucket and the SQL that names its inventory table.
pub(crate) struct Table {
    pub(crate) bucket: String,
    pub(crate) sql: String,
}

/// SQL with `?` placeholders with the values to bind to them.
#[derive(Debug, Default)]
pub(crate) struct Statement {
    pub(crate) sql: String,
    pub(crate) values: Vec<Value>,
}

impl Statement {
    fn push(&mut self, sql: &str) {
        self.sql.push_str(sql);
    }

    fn bind(&mut self, value: Value) {
        self.sql.push('?');
        self.values.push(value);
    }
}

/// A page as a statement. This fetches an additional row after the limit to determine whether there
/// is a next page.
pub(crate) fn page_statement(tables: &[Table], params: &Params) -> Option<Statement> {
    let cursor = params.cursor.as_ref();
    // Contains the buckets before the cursor.
    let tables: Vec<&Table> = tables
        .iter()
        .filter(|table| cursor.is_none_or(|cursor| table.bucket >= cursor.bucket))
        .collect();
    if tables.is_empty() {
        return None;
    }

    let limit = Value::BigInt(i64::from(params.limit.get()) + 1);
    let mut statement = Statement::default();

    statement.push(&format!("select {COLUMNS} from ("));
    for (n, table) in tables.iter().enumerate() {
        if n > 0 {
            statement.push(" union all ");
        }
        // Key filters can run before the latest row is chosen, because every version of a key
        // has the same filter.
        statement.push(&format!(
            "(select * from (select {COLUMNS}, is_delete_marker from {} where ",
            table.sql
        ));
        key_filter(&mut statement, params.key.as_ref());
        if let Some(cursor) = cursor
            && table.bucket == cursor.bucket
        {
            statement.push(" and key > ");
            statement.bind(Value::Text(cursor.key.clone()));
        }
        statement.push(
            " qualify row_number() over (partition by key order by sequence_number desc) = 1) \
             where not coalesce(is_delete_marker, false)",
        );
        // Attribute filters run after the latest row is chosen, so an older version can't match
        // in place of the current one.
        attribute_filters(&mut statement, params);
        statement.push(" order by key limit ");
        statement.bind(limit.clone());
        statement.push(")");
    }
    statement.push(") order by bucket, key limit ");
    statement.bind(limit);

    Some(statement)
}

/// The page from a statement. The statement fetches an additional row after the limit to
/// determine if there is a next page.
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

fn key_filter(statement: &mut Statement, key: Option<&KeyFilter>) {
    match key {
        None => statement.push("true"),
        Some(KeyFilter::Exact(key)) => {
            statement.push("key = ");
            statement.bind(Value::Text(key.clone()));
        }
        Some(KeyFilter::Prefix(prefix)) if prefix.is_empty() => statement.push("true"),
        Some(KeyFilter::Prefix(prefix)) => {
            statement.push("starts_with(key, ");
            statement.bind(Value::Text(prefix.clone()));
            statement.push(")");
        }
        // DuckDB's `like` has no escape character unless one is given.
        Some(KeyFilter::Pattern(pattern)) => {
            statement.push("key like ");
            statement.bind(Value::Text(pattern.to_like()));
            statement.push(" escape '\\'");
        }
    }
}

fn attribute_filters(statement: &mut Statement, params: &Params) {
    if !params.storage_classes.is_empty() {
        statement.push(" and storage_class in (");
        for (n, class) in params.storage_classes.iter().enumerate() {
            if n > 0 {
                statement.push(", ");
            }
            statement.bind(Value::Text(class.as_str().to_string()));
        }
        statement.push(")");
    }

    if let Some(min) = params.min_size {
        statement.push(" and size >= ");
        statement.bind(size(min));
    }

    if let Some(max) = params.max_size {
        statement.push(" and size <= ");
        statement.bind(size(max));
    }

    if let Some(after) = params.modified_after {
        statement.push(" and last_modified_date >= ");
        statement.bind(timestamp(after));
    }

    if let Some(before) = params.modified_before {
        statement.push(" and last_modified_date < ");
        statement.bind(timestamp(before));
    }
}

/// Get the size as a `BIGINT`.
fn size(size: u64) -> Value {
    Value::BigInt(i64::try_from(size).unwrap_or(i64::MAX))
}

/// Get the timestamp as a `TIMESTAMP`s in UTC.
fn timestamp(time: DateTime<Utc>) -> Value {
    Value::Timestamp(TimeUnit::Microsecond, time.timestamp_micros())
}

/// Reads a row of a page. `archive_tiers` says whether a bucket uses Intelligent-Tiering's archive
/// tiers.
pub(crate) fn read_record(
    row: &Row<'_>,
    archive_tiers: impl Fn(&str) -> bool,
) -> duckdb::Result<Record> {
    let bucket: String = row.get("bucket")?;
    let storage_class = StorageClass::from(row.get::<_, String>("storage_class")?);

    Ok(Record {
        key: row.get("key")?,
        version_id: row.get("version_id")?,
        size: row.get("size")?,
        last_modified: row.get("last_modified_date")?,
        e_tag: row.get("e_tag")?,
        is_archived: storage_class.is_archived(archive_tiers(&bucket)),
        storage_class,
        checksum_algorithm: row.get("checksum_algorithm")?,
        bucket,
    })
}

#[cfg(test)]
mod tests {
    use duckdb::{Connection, params};

    use super::*;
    use crate::{Cursor, KeyFilter, Limit, Params, Record, StorageClass};

    fn synthetic() -> (Connection, Vec<Table>) {
        synthetic_with(1000)
    }

    fn synthetic_with(keys: u64) -> (Connection, Vec<Table>) {
        let conn = Connection::open_in_memory().unwrap();
        let tables = vec![
            Table {
                bucket: "bucket-a".into(),
                sql: "inventory_a".into(),
            },
            Table {
                bucket: "bucket-b".into(),
                sql: "inventory_b".into(),
            },
        ];
        for table in &tables {
            create_inventory(&conn, &table.sql);
            fill_synthetic(&conn, table, keys);
        }
        (conn, tables)
    }

    fn create_inventory(conn: &Connection, table: &str) {
        conn.execute_batch(&format!(
            "create table {table} (bucket varchar, key varchar, sequence_number varchar, \
             version_id varchar, is_delete_marker boolean, size bigint, \
             last_modified_date timestamp, e_tag varchar, storage_class varchar, \
             checksum_algorithm varchar)"
        ))
        .unwrap();
    }

    fn fill_synthetic(conn: &Connection, table: &Table, keys: u64) {
        let mut appender = conn.appender(&table.sql).unwrap();
        for i in 0..keys * 3 {
            let k = i / 3;
            appender
                .append_row(params![
                    table.bucket,
                    key(k),
                    format!("{i:020}"),
                    format!("v{}", i % 3),
                    i % 3 == 2 && k % 10 == 0,
                    (k * 10 + i % 3) as i64,
                    modified(i),
                    format!("etag-{i}"),
                    storage_class(k),
                    "CRC64NVME",
                ])
                .unwrap();
        }
    }

    fn modified(i: u64) -> Value {
        const START: i64 = 1_767_225_600;
        Value::Timestamp(TimeUnit::Microsecond, (START + i as i64) * 1_000_000)
    }

    fn storage_class(k: u64) -> &'static str {
        match k % 20 {
            0 => "GLACIER",
            1 => "DEEP_ARCHIVE",
            2 => "INTELLIGENT_TIERING",
            _ => "STANDARD",
        }
    }

    fn query(conn: &Connection, tables: &[Table], params: &Params) -> Vec<Record> {
        let Some(statement) = page_statement(tables, params) else {
            return vec![];
        };
        let mut prepared = conn.prepare(&statement.sql).unwrap();
        prepared
            .query_map(duckdb::params_from_iter(&statement.values), |row| {
                read_record(row, |_| false)
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn params(query: &str) -> Params {
        Params::from_query(query).unwrap()
    }

    fn keys(records: &[Record]) -> Vec<(&str, &str)> {
        records
            .iter()
            .map(|record| (record.bucket.as_str(), record.key.as_str()))
            .collect()
    }

    fn key(k: u64) -> String {
        format!(
            "pipeline/development/analysis/wf{:02}/run{:06}/file{k:08}.bam",
            k % 7,
            k / 100
        )
    }

    fn in_both(ks: &[u64]) -> Vec<(String, String)> {
        let mut keys: Vec<_> = ["bucket-a", "bucket-b"]
            .iter()
            .flat_map(|bucket| ks.iter().map(|k| (bucket.to_string(), key(*k))))
            .collect();
        keys.sort();
        keys
    }

    fn owned(keys: Vec<(&str, &str)>) -> Vec<(String, String)> {
        keys.into_iter()
            .map(|(bucket, key)| (bucket.to_string(), key.to_string()))
            .collect()
    }

    fn with_key(glob: &str) -> Params {
        Params {
            key: Some(KeyFilter::parse(glob).unwrap()),
            ..Params::default()
        }
    }

    #[derive(Clone)]
    struct Version {
        bucket: &'static str,
        key: &'static str,
        id: &'static str,
        size: i64,
        modified: &'static str,
        e_tag: &'static str,
        class: StorageClass,
        delete_marker: bool,
    }

    fn version(bucket: &'static str, key: &'static str) -> Version {
        Version {
            bucket,
            key,
            id: "v",
            size: 1,
            modified: "2026-01-01T00:00:00Z",
            e_tag: "e",
            class: StorageClass::Standard,
            delete_marker: false,
        }
    }

    impl Version {
        fn id(self, id: &'static str) -> Self {
            Self { id, ..self }
        }

        fn size(self, size: i64) -> Self {
            Self { size, ..self }
        }

        fn modified(self, modified: &'static str) -> Self {
            Self { modified, ..self }
        }

        fn e_tag(self, e_tag: &'static str) -> Self {
            Self { e_tag, ..self }
        }

        fn class(self, class: StorageClass) -> Self {
            Self { class, ..self }
        }

        fn delete_marker(self) -> Self {
            Self {
                delete_marker: true,
                ..self
            }
        }
    }

    struct Inventory {
        conn: Connection,
        tables: Vec<Table>,
    }

    impl Inventory {
        fn oldest_first(versions: impl IntoIterator<Item = Version>) -> Self {
            let versions: Vec<Version> = versions.into_iter().collect();
            let mut buckets: Vec<&str> = versions.iter().map(|version| version.bucket).collect();
            buckets.sort();
            buckets.dedup();

            let conn = Connection::open_in_memory().unwrap();
            let tables: Vec<Table> = buckets
                .iter()
                .enumerate()
                .map(|(n, bucket)| Table {
                    bucket: bucket.to_string(),
                    sql: format!("inventory_{n}"),
                })
                .collect();
            for table in &tables {
                create_inventory(&conn, &table.sql);
                let mut appender = conn.appender(&table.sql).unwrap();
                let in_bucket = versions
                    .iter()
                    .enumerate()
                    .filter(|(_, version)| version.bucket == table.bucket);
                for (sequence, version) in in_bucket {
                    let modified: DateTime<Utc> = version.modified.parse().unwrap();
                    appender
                        .append_row(params![
                            version.bucket,
                            version.key,
                            format!("{sequence:020}"),
                            version.id,
                            version.delete_marker,
                            version.size,
                            Value::Timestamp(TimeUnit::Microsecond, modified.timestamp_micros()),
                            version.e_tag,
                            version.class.as_str(),
                            "CRC64NVME",
                        ])
                        .unwrap();
                }
            }

            Self { conn, tables }
        }

        fn page(&self, params: &Params) -> Vec<Record> {
            query(&self.conn, &self.tables, params)
        }
    }

    #[test]
    fn exact_key_returns_latest_version() {
        let db = Inventory::oldest_first([
            version("bucket-a", "a.bam").id("v1").size(10),
            version("bucket-a", "a.bam")
                .id("v2")
                .size(12)
                .modified("2026-01-01T00:00:05Z")
                .e_tag("abc")
                .class(StorageClass::DeepArchive),
            version("bucket-a", "a.bam.bai"),
        ]);

        assert_eq!(
            db.page(&with_key("a.bam")),
            [Record {
                bucket: "bucket-a".into(),
                key: "a.bam".into(),
                version_id: Some("v2".into()),
                size: 12,
                last_modified: "2026-01-01T00:00:05Z".parse().unwrap(),
                e_tag: "abc".into(),
                storage_class: StorageClass::DeepArchive,
                is_archived: Some(true),
                checksum_algorithm: Some("CRC64NVME".into()),
            }]
        );
    }

    #[test]
    fn attribute_filters_apply_to_current_version() {
        let db = Inventory::oldest_first([
            version("bucket-a", "a.bam").size(10),
            version("bucket-a", "a.bam").size(12),
        ]);

        assert!(db.page(&params("maxSize=10")).is_empty());
        assert_eq!(
            keys(&db.page(&params("minSize=12&maxSize=12"))),
            [("bucket-a", "a.bam")]
        );
    }

    #[test]
    fn storage_classes() {
        let db = Inventory::oldest_first([
            version("bucket-a", "deep.bam").class(StorageClass::DeepArchive),
            version("bucket-a", "glacier.bam").class(StorageClass::Glacier),
            version("bucket-a", "standard.bam"),
            version("bucket-b", "tiering.bam").class(StorageClass::IntelligentTiering),
        ]);

        assert_eq!(
            keys(&db.page(&params(
                "storageClass=DEEP_ARCHIVE&storageClass=INTELLIGENT_TIERING"
            ))),
            [("bucket-a", "deep.bam"), ("bucket-b", "tiering.bam")]
        );
    }

    #[test]
    fn size_bounds_inclusive() {
        let db = Inventory::oldest_first([
            version("bucket-a", "11.bam").size(11),
            version("bucket-a", "12.bam").size(12),
            version("bucket-a", "22.bam").size(22),
            version("bucket-a", "23.bam").size(23),
        ]);

        assert_eq!(
            keys(&db.page(&params("minSize=12&maxSize=22"))),
            [("bucket-a", "12.bam"), ("bucket-a", "22.bam")]
        );
    }

    #[test]
    fn time_range_includes_start_excludes_end() {
        let db = Inventory::oldest_first([
            version("bucket-a", "1-before.bam").modified("2026-01-01T00:00:04Z"),
            version("bucket-a", "2-start.bam").modified("2026-01-01T00:00:05Z"),
            version("bucket-a", "3-middle.bam").modified("2026-01-01T00:00:08Z"),
            version("bucket-a", "4-end.bam").modified("2026-01-01T00:00:11Z"),
        ]);

        assert_eq!(
            keys(&db.page(&params(
                "modifiedAfter=2026-01-01T00:00:05Z&modifiedBefore=2026-01-01T00:00:11Z"
            ))),
            [("bucket-a", "2-start.bam"), ("bucket-a", "3-middle.bam")]
        );
    }

    #[test]
    fn prefix_keys() {
        let db = Inventory::oldest_first([
            version("bucket-a", "runs/wf01/a.bam"),
            version("bucket-a", "runs/wf01/b.bam"),
            version("bucket-a", "runs/wf02/a.bam"),
            version("bucket-b", "runs/wf01/c.bam"),
            version("bucket-b", "old/runs/wf01/d.bam"),
        ]);

        assert_eq!(
            keys(&db.page(&with_key("runs/wf01/*"))),
            [
                ("bucket-a", "runs/wf01/a.bam"),
                ("bucket-a", "runs/wf01/b.bam"),
                ("bucket-b", "runs/wf01/c.bam"),
            ]
        );
    }

    #[test]
    fn pattern_keys() {
        let db = Inventory::oldest_first([
            version("bucket-a", "runs/wf01/file1.bam"),
            version("bucket-a", "runs/wf01/file1.bam.bai"),
            version("bucket-a", "runs/wf01/file10.bam"),
            version("bucket-a", "runs/wf02/file2.bam"),
            version("bucket-a", "runs/wf10/file1.bam"),
        ]);

        assert_eq!(
            keys(&db.page(&with_key("runs/wf0?/file?.bam"))),
            [
                ("bucket-a", "runs/wf01/file1.bam"),
                ("bucket-a", "runs/wf02/file2.bam"),
            ]
        );
        assert_eq!(
            keys(&db.page(&with_key("*/file1.*"))),
            [
                ("bucket-a", "runs/wf01/file1.bam"),
                ("bucket-a", "runs/wf01/file1.bam.bai"),
                ("bucket-a", "runs/wf10/file1.bam"),
            ]
        );
    }

    #[test]
    fn special_characters_match() {
        let db = Inventory::oldest_first(
            [
                "a%b", "axb", "a_b", r"a\b", "a*b", "a?b", "ab", "\u{e9}", "e\u{301}",
            ]
            .map(|key| version("bucket-a", key)),
        );
        let matches = |glob: &str| -> Vec<String> {
            db.page(&with_key(glob))
                .into_iter()
                .map(|record| record.key)
                .collect()
        };

        assert_eq!(matches("a%b"), ["a%b"]);
        assert_eq!(matches("a%*"), ["a%b"]);
        assert_eq!(matches("a_*"), ["a_b"]);
        assert_eq!(matches("*%*"), ["a%b"]);
        assert_eq!(matches("*_*"), ["a_b"]);
        assert_eq!(matches(r"*\\*"), [r"a\b"]);
        assert_eq!(matches(r"*\**"), ["a*b"]);
        assert_eq!(matches(r"*\?*"), ["a?b"]);
        assert_eq!(matches("a?b"), ["a%b", "a*b", "a?b", r"a\b", "a_b", "axb"]);
        assert_eq!(matches("?"), ["\u{e9}"]);
    }

    #[test]
    fn paging_returns_every_current_object() {
        let (conn, tables) = synthetic();
        let mut params = Params {
            limit: Limit::try_from(70).unwrap(),
            ..Params::default()
        };
        let mut all = Vec::new();

        loop {
            let page = into_page(query(&conn, &tables, &params), params.limit);
            assert!(page.results.len() <= 70);
            all.extend(page.results);
            match page.next_cursor {
                Some(cursor) => params.cursor = Some(cursor),
                None => break,
            }
        }
        let live: Vec<u64> = (0..1000).filter(|k| k % 10 != 0).collect();

        assert_eq!(owned(keys(&all)), in_both(&live));
    }

    #[test]
    fn no_buckets_after_the_cursor() {
        let (_, tables) = synthetic();
        let params = Params {
            cursor: Some(Cursor {
                bucket: "bucket-c".into(),
                key: "a".into(),
            }),
            ..Params::default()
        };

        assert!(page_statement(&tables, &params).is_none());
        assert!(page_statement(&[], &Params::default()).is_none());
    }

    #[test]
    fn variants_run() {
        let (conn, tables) = synthetic_with(10);
        let globs = [
            None,
            Some("pipeline/development/analysis/wf01/run000000/file00000001.bam"),
            Some("pipeline/*"),
            Some("*"),
            Some("*/wf0?/*"),
        ];
        let cursors = [None, Some("bucket-a"), Some("bucket-b")];

        let all = Params {
            storage_classes: vec![StorageClass::Standard, StorageClass::Glacier],
            min_size: Some(0),
            max_size: Some(u64::MAX),
            modified_after: Some("2026-01-01T00:00:00Z".parse().unwrap()),
            modified_before: Some("2027-01-01T00:00:00Z".parse().unwrap()),
            ..Params::default()
        };
        let filters = [
            Params::default(),
            Params {
                storage_classes: all.storage_classes.clone(),
                ..Params::default()
            },
            Params {
                min_size: all.min_size,
                ..Params::default()
            },
            Params {
                max_size: all.max_size,
                ..Params::default()
            },
            Params {
                modified_after: all.modified_after,
                ..Params::default()
            },
            Params {
                modified_before: all.modified_before,
                ..Params::default()
            },
            all.clone(),
        ];

        for glob in globs {
            for cursor in cursors {
                for filter in &filters {
                    let params = Params {
                        key: glob.map(|glob| KeyFilter::parse(glob).unwrap()),
                        cursor: cursor.map(|bucket| Cursor {
                            bucket: bucket.into(),
                            key: "pipeline/development/analysis/wf03".into(),
                        }),
                        ..filter.clone()
                    };

                    query(&conn, &tables, &params);
                }
            }
        }
    }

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

    #[test]
    fn deleted_keys_not_returned() {
        let db = Inventory::oldest_first([
            version("bucket-a", "deleted.bam"),
            version("bucket-a", "deleted.bam").delete_marker(),
            version("bucket-a", "recreated.bam").delete_marker(),
            version("bucket-a", "recreated.bam"),
        ]);

        assert_eq!(
            keys(&db.page(&Params::default())),
            [("bucket-a", "recreated.bam")]
        );
    }
}
