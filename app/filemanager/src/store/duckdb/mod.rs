//! The no-cache storage backend, using DuckDB to read the S3 Metadata inventory tables.

mod statement;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use duckdb::{Connection, InterruptHandle};

use self::statement::{Statement, Table, page_statement, read_record};
use super::into_page;
use crate::{Bucket, Error, Page, Params, Record, Store};

/// The extensions the store loads. `iceberg` needs `parquet` and `avro`, which the
/// bundled DuckDB doesn't include.
const EXTENSIONS: [&str; 5] = ["aws", "httpfs", "parquet", "avro", "iceberg"];

/// The configuration for the DuckDB storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuckDbConfig {
    /// The region of the buckets and their tables.
    pub region: String,
    /// The max memory DuckDB uses, for example `8GB`.
    pub memory_limit: String,
    pub threads: u32,
    /// Where DuckDB sends data that doesn't fit in memory.
    pub temp_directory: PathBuf,
    /// Where the `aws`, `httpfs` and `iceberg` extensions are.
    pub extension_directory: PathBuf,
    /// Whether DuckDB may download extensions that are missing. Only for running locally.
    pub auto_install: bool,
}

/// Reads pages from the S3 Metadata inventory tables with DuckDB.
#[derive(Clone)]
pub struct DuckDbStore {
    conn: Arc<Mutex<Connection>>,
    tables: Arc<Vec<Table>>,
    archive_tiers: Arc<HashSet<String>>,
    buckets: Arc<Vec<Bucket>>,
}

impl DuckDbStore {
    /// Downloads the extensions the store loads into `directory` for packaging.
    pub fn install_extensions(directory: &Path) -> Result<(), Error> {
        let setup =
            |error: duckdb::Error| Error::Setup(format!("installing extensions failed: {error}"));

        let conn = Connection::open_in_memory().map_err(setup)?;
        conn.execute_batch(&format!(
            "set extension_directory = {}",
            literal(&directory.to_string_lossy())
        ))
        .map_err(setup)?;
        for extension in EXTENSIONS {
            conn.execute_batch(&format!("install {extension}"))
                .map_err(setup)?;
        }
        Ok(())
    }

    /// Sets up DuckDB, loads extensions and attaches each owner account's `aws-s3` table.
    pub fn connect(config: &DuckDbConfig, buckets: Vec<Bucket>) -> Result<Self, Error> {
        check_config(&config.region, &buckets)?;
        let setup =
            |error: duckdb::Error| Error::Setup(format!("setting up DuckDB failed: {error}"));

        let start = Instant::now();
        let conn = Connection::open_in_memory().map_err(setup)?;
        apply_settings(&conn, config).map_err(setup)?;
        load_extensions(&conn, config).map_err(setup)?;
        tracing::info!(elapsed_ms = elapsed_ms(start), "loaded the extensions");

        // Credentials from the chain expire, so DuckDB fetches them again when they do.
        let start = Instant::now();
        conn.execute_batch(&format!(
            "create secret (type s3, provider credential_chain, region {}, refresh auto)",
            literal(&config.region)
        ))
        .map_err(setup)?;
        tracing::info!(elapsed_ms = elapsed_ms(start), "created the secret");

        let mut accounts: Vec<&str> = buckets
            .iter()
            .map(|bucket| bucket.account.as_str())
            .collect();
        accounts.sort();
        accounts.dedup();

        for account in accounts {
            let start = Instant::now();
            conn.execute_batch(&format!(
                "attach {} as {} (type iceberg, endpoint_type s3_tables)",
                literal(&table_bucket_arn(&config.region, account)),
                identifier(&catalog(account))
            ))
            .map_err(setup)?;
            tracing::info!(
                account,
                elapsed_ms = elapsed_ms(start),
                "attached the table bucket"
            );
        }

        let tables = buckets
            .into_iter()
            .map(|bucket| {
                let table = inventory_table(&bucket);
                (bucket, table)
            })
            .collect();

        Ok(Self::with_tables(conn, tables))
    }

    /// A store over a connection that can read tables.
    pub(crate) fn with_tables(conn: Connection, tables: Vec<(Bucket, String)>) -> Self {
        let mut buckets: Vec<Bucket> = tables.iter().map(|(bucket, _)| bucket.clone()).collect();
        buckets.sort_by(|a, b| a.name.cmp(&b.name));

        let archive_tiers = tables
            .iter()
            .filter(|(bucket, _)| bucket.archive_tiers)
            .map(|(bucket, _)| bucket.name.clone())
            .collect();

        let mut tables: Vec<Table> = tables
            .into_iter()
            .map(|(bucket, sql)| Table {
                bucket: bucket.name,
                sql,
            })
            .collect();
        tables.sort_by(|a, b| a.bucket.cmp(&b.bucket));

        Self {
            conn: Arc::new(Mutex::new(conn)),
            tables: Arc::new(tables),
            archive_tiers: Arc::new(archive_tiers),
            buckets: Arc::new(buckets),
        }
    }

    /// Get the tables of the requested buckets.
    fn tables(&self, requested: &[String]) -> Result<Vec<Table>, Error> {
        if requested.is_empty() {
            return Ok(self.tables.to_vec());
        }

        if let Some(unknown) = requested
            .iter()
            .find(|name| !self.tables.iter().any(|table| &table.bucket == *name))
        {
            return Err(Error::InvalidParams(format!(
                "bucket: unknown bucket {unknown}"
            )));
        }

        Ok(self
            .tables
            .iter()
            .filter(|table| requested.contains(&table.bucket))
            .cloned()
            .collect())
    }
}

impl Store for DuckDbStore {
    async fn page(&self, params: Params) -> Result<Page, Error> {
        let tables = self.tables(&params.buckets)?;
        let archive_tiers = Arc::clone(&self.archive_tiers);
        // Create a dedicated connection which shared attached tables and caches.
        let conn = self
            .conn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_clone()
            .map_err(|error| query_error(Vec::new(), error))?;
        let interrupt = Interrupt::on_drop(&conn);
        let interrupted = interrupt.flag();

        let page = tokio::task::spawn_blocking(move || {
            let Some(statement) = page_statement(&tables, &params) else {
                return Ok(into_page(Vec::new(), params.limit));
            };

            let records = read(&conn, &statement, &archive_tiers).map_err(|error| {
                // Nothing waits for an interrupted page, so don't start more queries.
                let buckets = if interrupted.load(Ordering::Acquire) {
                    Vec::new()
                } else {
                    failing(&conn, &tables)
                };
                query_error(buckets, error)
            })?;

            Ok(into_page(records, params.limit))
        })
        .await;
        interrupt.disarm();
        page.map_err(|error| query_error(Vec::new(), error))?
    }

    fn buckets(&self) -> Vec<Bucket> {
        self.buckets.to_vec()
    }
}

fn read(
    conn: &Connection,
    statement: &Statement,
    archive_tiers: &HashSet<String>,
) -> duckdb::Result<Vec<Record>> {
    let mut prepared = conn.prepare(&statement.sql)?;
    prepared
        .query_map(duckdb::params_from_iter(&statement.values), |row| {
            read_record(row, |bucket| archive_tiers.contains(bucket))
        })?
        .collect()
}

/// Get the buckets where the tables can't be read.
fn failing(conn: &Connection, tables: &[Table]) -> Vec<String> {
    let readable = |table: &Table| -> duckdb::Result<()> {
        let mut statement = conn.prepare(&format!("select 1 from {} limit 1", table.sql))?;
        statement.query([])?.next()?;
        Ok(())
    };

    tables
        .iter()
        .filter(|table| readable(table).is_err())
        .map(|table| table.bucket.clone())
        .collect()
}

fn query_error(
    buckets: Vec<String>,
    error: impl std::error::Error + Send + Sync + 'static,
) -> Error {
    Error::Query {
        buckets,
        source: Box::new(error),
    }
}

/// The milliseconds since `start`, for logging how long setting up takes.
fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Interrupts a page's query when the page is dropped before the query finishes.
struct Interrupt {
    handle: Arc<InterruptHandle>,
    interrupted: Arc<AtomicBool>,
    armed: bool,
}

impl Interrupt {
    fn on_drop(conn: &Connection) -> Self {
        Self {
            handle: conn.interrupt_handle(),
            interrupted: Arc::new(AtomicBool::new(false)),
            armed: true,
        }
    }

    /// Whether the query was interrupted, for the query's thread to check.
    fn flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.interrupted)
    }

    /// The query finished, so dropping this no longer interrupts it.
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for Interrupt {
    fn drop(&mut self) {
        if self.armed {
            self.interrupted.store(true, Ordering::Release);
            self.handle.interrupt();
        }
    }
}

/// Loads the extensions from the extension directory installing them first.
fn load_extensions(conn: &Connection, config: &DuckDbConfig) -> duckdb::Result<()> {
    for extension in EXTENSIONS {
        if config.auto_install {
            conn.execute_batch(&format!("install {extension}"))?;
        }
        conn.execute_batch(&format!("load {extension}"))?;
    }
    Ok(())
}

fn apply_settings(conn: &Connection, config: &DuckDbConfig) -> duckdb::Result<()> {
    conn.execute_batch(&format!(
        "set memory_limit = {}; set threads = {}; set temp_directory = {}; \
         set extension_directory = {}; set autoinstall_known_extensions = {}; \
         set autoload_known_extensions = {};",
        literal(&config.memory_limit),
        config.threads,
        literal(&config.temp_directory.to_string_lossy()),
        literal(&config.extension_directory.to_string_lossy()),
        config.auto_install,
        config.auto_install,
    ))
}

/// The ARN of an account `aws-s3` table bucket.
fn table_bucket_arn(region: &str, account: &str) -> String {
    format!("arn:aws:s3tables:{region}:{account}:bucket/aws-s3")
}

/// The name an account `aws-s3` table bucket.
fn catalog(account: &str) -> String {
    format!("account_{account}")
}

/// The SQL that names the bucket's inventory table. S3 Metadata's namespace for a bucket is `b_` and
/// its name, with `.` replaced by `_`.
fn inventory_table(bucket: &Bucket) -> String {
    let namespace = format!("b_{}", bucket.name.replace('.', "_"));

    format!(
        "{}.{}.{}",
        identifier(&catalog(&bucket.account)),
        identifier(&namespace),
        identifier("inventory")
    )
}

/// Check the config so that valid values are passed in.
fn check_config(region: &str, buckets: &[Bucket]) -> Result<(), Error> {
    let is_region = !region.is_empty()
        && region
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !is_region {
        return Err(Error::Setup(format!("invalid region: {region:?}")));
    }

    for bucket in buckets {
        let is_account =
            bucket.account.len() == 12 && bucket.account.bytes().all(|byte| byte.is_ascii_digit());
        if !is_account {
            return Err(Error::Setup(format!(
                "invalid account for {}: {:?}",
                bucket.name, bucket.account
            )));
        }
    }

    Ok(())
}

/// A SQL string literal.
fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    pub(crate) use super::statement::tests::{Inventory, version};
    use super::*;
    use crate::{Params, Store};

    pub(crate) fn store(db: Inventory, archive_tiers: &[&str]) -> DuckDbStore {
        let tables = db
            .tables
            .into_iter()
            .map(|table| {
                let bucket = Bucket {
                    name: table.bucket.clone(),
                    account: "123456789012".into(),
                    archive_tiers: archive_tiers.contains(&table.bucket.as_str()),
                };
                (bucket, table.sql)
            })
            .collect();
        DuckDbStore::with_tables(db.conn, tables)
    }

    fn two_buckets() -> DuckDbStore {
        store(
            Inventory::oldest_first([version("bucket-a", "a.bam"), version("bucket-b", "b.bam")]),
            &[],
        )
    }

    fn params(query: &str) -> Params {
        Params::from_query(query).unwrap()
    }

    fn keys(page: &Page) -> Vec<(&str, &str)> {
        page.results
            .iter()
            .map(|record| (record.bucket.as_str(), record.key.as_str()))
            .collect()
    }

    #[tokio::test]
    async fn every_bucket_by_default() {
        let page = two_buckets().page(Params::default()).await.unwrap();

        assert_eq!(keys(&page), [("bucket-a", "a.bam"), ("bucket-b", "b.bam")]);
    }

    #[tokio::test]
    async fn requested_buckets_only() {
        let page = two_buckets().page(params("bucket=bucket-b")).await.unwrap();

        assert_eq!(keys(&page), [("bucket-b", "b.bam")]);
    }

    #[tokio::test]
    async fn unknown_bucket_is_invalid() {
        let result = two_buckets().page(params("bucket=bucket-c")).await;

        assert!(matches!(result, Err(Error::InvalidParams(_))), "{result:?}");
    }

    #[tokio::test]
    async fn archive_tiers_make_intelligent_tiering_unknown() {
        let store = store(
            Inventory::oldest_first([
                version("bucket-a", "a.bam").class(crate::StorageClass::IntelligentTiering),
                version("bucket-b", "b.bam").class(crate::StorageClass::IntelligentTiering),
            ]),
            &["bucket-a"],
        );
        let page = store.page(Params::default()).await.unwrap();
        let archived: Vec<_> = page
            .results
            .iter()
            .map(|record| record.is_archived)
            .collect();

        assert_eq!(archived, [None, Some(false)]);
    }

    #[tokio::test]
    async fn pages_carry_next_cursor() {
        let store = store(
            Inventory::oldest_first([
                version("bucket-a", "a.bam"),
                version("bucket-a", "b.bam"),
                version("bucket-b", "c.bam"),
            ]),
            &[],
        );

        let first = store.page(params("limit=2")).await.unwrap();
        let cursor = first.next_cursor.clone().unwrap();
        let second = store
            .page(params(&format!("limit=2&cursor={}", cursor.encode())))
            .await
            .unwrap();

        assert_eq!(keys(&first), [("bucket-a", "a.bam"), ("bucket-a", "b.bam")]);
        assert_eq!(keys(&second), [("bucket-b", "c.bam")]);
        assert_eq!(second.next_cursor, None);
    }

    #[tokio::test]
    async fn failing_bucket() {
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")]);
        let mut tables = vec![(
            Bucket {
                name: "bucket-a".into(),
                account: "123456789012".into(),
                archive_tiers: false,
            },
            db.tables[0].sql.clone(),
        )];
        tables.push((
            Bucket {
                name: "bucket-b".into(),
                account: "123456789012".into(),
                archive_tiers: false,
            },
            "missing".into(),
        ));
        let store = DuckDbStore::with_tables(db.conn, tables);

        let result = store.page(Params::default()).await;

        assert!(
            matches!(&result, Err(Error::Query { buckets, .. }) if buckets == &["bucket-b"]),
            "{result:?}"
        );
    }

    #[test]
    fn dropped_page_interrupts_query() {
        // With one blocking thread, the fast page only runs once the slow page's query stops.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")]);
        // Scanning this takes hours, but it never matches a row, so it uses no memory.
        db.conn
            .execute_batch(&format!(
                "create view slow as select inventory.* from {} inventory, \
                 range(1_000_000_000_000_000) where md5(range::varchar) = ''",
                db.tables[0].sql
            ))
            .unwrap();
        let tables = vec![
            (bucket("bucket-a", "123456789012"), db.tables[0].sql.clone()),
            (bucket("bucket-b", "123456789012"), "slow".into()),
        ];
        let store = DuckDbStore::with_tables(db.conn, tables);

        let fast = runtime.block_on(async {
            let slow = store.page(params("bucket=bucket-b"));
            let dropped = tokio::time::timeout(Duration::from_millis(200), slow).await;
            assert!(dropped.is_err(), "the slow page finished");

            tokio::time::timeout(
                Duration::from_secs(5),
                store.page(params("bucket=bucket-a")),
            )
            .await
        });
        // Don't wait for a query that wasn't interrupted.
        runtime.shutdown_timeout(Duration::from_secs(1));

        assert!(matches!(fast, Ok(Ok(_))), "{fast:?}");
    }

    fn bucket(name: &str, account: &str) -> Bucket {
        Bucket {
            name: name.into(),
            account: account.into(),
            archive_tiers: false,
        }
    }

    fn config() -> DuckDbConfig {
        DuckDbConfig {
            region: "ap-southeast-2".into(),
            memory_limit: "1GiB".into(),
            threads: 3,
            temp_directory: "/tmp/filemanager/duckdb-temp".into(),
            extension_directory: "/tmp/filemanager/duckdb-extensions".into(),
            auto_install: false,
        }
    }

    #[test]
    fn settings_applied() {
        let conn = Connection::open_in_memory().unwrap();
        apply_settings(&conn, &config()).unwrap();
        let setting = |name: &str| -> String {
            conn.query_row(
                &format!("select current_setting('{name}')::varchar"),
                [],
                |row| row.get(0),
            )
            .unwrap()
        };

        assert_eq!(setting("threads"), "3");
        assert_eq!(setting("memory_limit"), "1.0 GiB");
        assert_eq!(setting("temp_directory"), "/tmp/filemanager/duckdb-temp");
        assert_eq!(
            setting("extension_directory"),
            "/tmp/filemanager/duckdb-extensions"
        );
        assert_eq!(setting("autoinstall_known_extensions"), "false");
        assert_eq!(setting("autoload_known_extensions"), "false");
    }

    #[test]
    fn connect_without_packaged_extensions() {
        let empty = std::env::temp_dir().join("filemanager-test-no-extensions");
        let config = DuckDbConfig {
            extension_directory: empty,
            ..config()
        };
        let result = DuckDbStore::connect(&config, vec![bucket("a", "123456789012")]);

        assert!(matches!(result, Err(Error::Setup(_))));
    }

    #[test]
    #[ignore = "downloads DuckDB extensions"]
    fn installed_extensions() {
        let directory = std::env::temp_dir().join(format!(
            "filemanager-test-extensions-{}",
            std::process::id()
        ));
        let config = DuckDbConfig {
            extension_directory: directory.clone(),
            ..config()
        };

        DuckDbStore::install_extensions(&directory).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        apply_settings(&conn, &config).unwrap();
        let loaded = load_extensions(&conn, &config);
        std::fs::remove_dir_all(&directory).unwrap();

        assert!(loaded.is_ok(), "{loaded:?}");
    }

    #[test]
    fn table_references_naming() {
        assert_eq!(
            table_bucket_arn("ap-southeast-2", "123456789012"),
            "arn:aws:s3tables:ap-southeast-2:123456789012:bucket/aws-s3"
        );
        assert_eq!(
            inventory_table(&bucket("my.bucket-1", "123456789012")),
            r#""account_123456789012"."b_my_bucket-1"."inventory""#
        );
    }

    #[test]
    fn invalid_accounts_and_regions_rejected() {
        assert!(check_config("ap-southeast-2", &[bucket("a", "123456789012")]).is_ok());
        for account in [
            "12345678901",
            "1234567890123",
            "12345678901a", // pragma: allowlist secret
            "123456789012'",
        ] {
            let result = check_config("ap-southeast-2", &[bucket("a", account)]);

            assert!(
                matches!(result, Err(Error::Setup(_))),
                "{account}: {result:?}"
            );
        }
        for region in ["", "AP-SOUTHEAST-2", "ap-southeast-2'"] {
            let result = check_config(region, &[bucket("a", "123456789012")]);

            assert!(
                matches!(result, Err(Error::Setup(_))),
                "{region}: {result:?}"
            );
        }
    }
}

/// Checks against real S3 Metadata tables, ignored by default. Run them with credentials for an
/// `orcabus-file-manager-v2-*` role in BETA, and the buckets in `FILEMANAGER_TEST_BUCKETS`, in the
/// same JSON as the API's `--buckets`.
#[cfg(test)]
mod integration {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use duckdb::types::Value;

    use super::*;
    use crate::{KeyFilter, Limit};

    /// The columns the page statement reads, and their types.
    const COLUMNS: [(&str, &str); 10] = [
        ("bucket", "VARCHAR"),
        ("key", "VARCHAR"),
        ("sequence_number", "VARCHAR"),
        ("version_id", "VARCHAR"),
        ("is_delete_marker", "BOOLEAN"),
        ("size", "BIGINT"),
        ("last_modified_date", "TIMESTAMP"),
        ("e_tag", "VARCHAR"),
        ("storage_class", "VARCHAR"),
        ("checksum_algorithm", "VARCHAR"),
    ];

    fn buckets() -> Vec<Bucket> {
        let json = std::env::var("FILEMANAGER_TEST_BUCKETS").expect("FILEMANAGER_TEST_BUCKETS");
        serde_json::from_str(&json).unwrap()
    }

    fn connect() -> DuckDbStore {
        let home = PathBuf::from(std::env::var_os("HOME").expect("HOME"));
        let config = DuckDbConfig {
            region: std::env::var("AWS_REGION").unwrap_or_else(|_| "ap-southeast-2".into()),
            memory_limit: "4GB".into(),
            threads: 4,
            temp_directory: std::env::temp_dir().join("filemanager-duckdb"),
            extension_directory: home.join(".duckdb").join("extensions"),
            auto_install: true,
        };
        DuckDbStore::connect(&config, buckets()).unwrap()
    }

    #[test]
    #[ignore = "reads real tables, needs FILEMANAGER_TEST_BUCKETS and BETA credentials"]
    fn inventory_columns_and_types() {
        let store = connect();
        let conn = store.conn.lock().unwrap();

        for table in store.tables.iter() {
            let mut statement = conn.prepare(&format!("describe {}", table.sql)).unwrap();
            let columns: HashMap<String, String> = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();

            for (name, column_type) in COLUMNS {
                assert_eq!(
                    columns.get(name).map(String::as_str),
                    Some(column_type),
                    "{}: {name}",
                    table.bucket
                );
            }
        }
    }

    #[tokio::test]
    #[ignore = "reads real tables, needs FILEMANAGER_TEST_BUCKETS and BETA credentials"]
    async fn buckets_answers_page() {
        let store = connect();

        for bucket in buckets() {
            let params = Params {
                buckets: vec![bucket.name.clone()],
                limit: Limit::try_from(5).unwrap(),
                ..Params::default()
            };
            let page = store.page(params).await.unwrap();

            assert!(page.results.len() <= 5, "{}", bucket.name);
            assert!(
                page.results
                    .iter()
                    .all(|record| record.bucket == bucket.name),
                "{}",
                bucket.name
            );
        }
    }

    #[test]
    #[ignore = "reads real tables, needs FILEMANAGER_TEST_BUCKETS and BETA credentials"]
    fn bound_and_literal_pages() {
        let store = connect();
        let conn = store.conn.lock().unwrap().try_clone().unwrap();
        let tables = store.tables.to_vec();
        let none = HashSet::new();

        let first = Params {
            limit: Limit::try_from(1).unwrap(),
            ..Params::default()
        };
        let sample = read(&conn, &page_statement(&tables, &first).unwrap(), &none).unwrap();
        let key = &sample.first().expect("a bucket with objects").key;
        let prefix = key.rfind('/').map_or(key.as_str(), |end| &key[..=end]);
        let segments: Vec<&str> = key.split('/').collect();
        let infix = segments[..segments.len().saturating_sub(1)]
            .iter()
            .copied()
            .max_by_key(|segment| segment.chars().filter(char::is_ascii_digit).count())
            .unwrap_or(key);

        for (name, glob) in [
            ("prefix", format!("{}*", escape_glob(prefix))),
            ("infix", format!("*{}*", escape_glob(infix))),
        ] {
            let params = Params {
                key: Some(KeyFilter::parse(&glob).unwrap()),
                ..Params::default()
            };
            let statement = page_statement(&tables, &params).unwrap();
            let literal = inline(&statement);

            let mut rows = 0;
            let bound = timed(|| rows = read(&conn, &statement, &none).unwrap().len());
            let literal_times = timed(|| {
                let literal = Statement {
                    sql: literal.clone(),
                    values: Vec::new(),
                };
                read(&conn, &literal, &none).unwrap();
            });

            println!("== {name}: {rows} rows");
            println!("bound: {bound:?}");
            println!("literal: {literal_times:?}");
            println!(
                "bound plan:\n{}",
                explain(&conn, &statement.sql, &statement.values)
            );
            println!("literal plan:\n{}", explain(&conn, &literal, &[]));
        }
    }

    fn escape_glob(text: &str) -> String {
        text.replace('\\', r"\\")
            .replace('*', r"\*")
            .replace('?', r"\?")
    }

    fn inline(statement: &Statement) -> String {
        let mut values = statement.values.iter();
        statement
            .sql
            .chars()
            .map(|char| match char {
                '?' => match values.next() {
                    Some(Value::Text(text)) => literal(text),
                    Some(Value::BigInt(number)) => number.to_string(),
                    other => panic!("can't inline {other:?}"),
                },
                char => char.to_string(),
            })
            .collect()
    }

    fn timed(mut run: impl FnMut()) -> Vec<Duration> {
        (0..3)
            .map(|_| {
                let start = Instant::now();
                run();
                start.elapsed()
            })
            .collect()
    }

    fn explain(conn: &Connection, sql: &str, values: &[Value]) -> String {
        let mut statement = conn.prepare(&format!("explain {sql}")).unwrap();
        statement
            .query_map(duckdb::params_from_iter(values), |row| {
                row.get::<_, String>(1)
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n")
    }
}
