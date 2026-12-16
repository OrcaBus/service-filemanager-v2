//! The page statement, moved from the engine spike that ADR 0007 records.
//!
//! Each page is one SQL statement: a `UNION ALL` with a branch per bucket, from the cursor's bucket
//! onwards. A branch filters keys, keeps the latest row per key, drops delete markers, applies
//! the attribute filters, then orders by key with the page's limit. The whole statement orders by
//! bucket and key with the same limit.
//!
//! Key and attribute filters are still SQL expressions here, as they were in the spike.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "nothing outside the tests builds pages yet")
)]

/// A bucket and the SQL that names its inventory table.
pub(crate) struct Table {
    pub(crate) bucket: String,
    pub(crate) sql: String,
}

/// The last row of the previous page, as (bucket, key).
pub(crate) type Cursor = (String, String);

/// The current objects in a table that match `key_filter`: the latest row per key, unless that
/// row is a delete marker. Key filters can run first, because every version of a key shares it.
pub(crate) fn current_sql(table: &str, key_filter: &str) -> String {
    format!(
        "SELECT * FROM (\
           SELECT bucket, key, version_id, size, last_modified_date, e_tag, storage_class, \
                  checksum_algorithm, is_delete_marker \
           FROM {table} WHERE {key_filter} \
           QUALIFY row_number() OVER (PARTITION BY key ORDER BY sequence_number DESC) = 1\
         ) WHERE NOT coalesce(is_delete_marker, false)"
    )
}

/// One page as a single statement. Attribute filters run after the latest version is chosen, so
/// an older version can't match in place of the current one.
pub(crate) fn page_sql(
    tables: &[Table],
    key_filter: &str,
    attribute_filter: &str,
    cursor: Option<&Cursor>,
    limit: u32,
) -> String {
    let branches: Vec<String> = tables
        .iter()
        .filter(|table| cursor.is_none_or(|(bucket, _)| &table.bucket >= bucket))
        .map(|table| {
            let filter = match cursor {
                Some((bucket, key)) if &table.bucket == bucket => {
                    format!("({key_filter}) AND key > {}", literal(key))
                }
                _ => key_filter.to_string(),
            };
            format!(
                "(SELECT * FROM ({}) WHERE {attribute_filter} ORDER BY key LIMIT {limit})",
                current_sql(&table.sql, &filter)
            )
        })
        .collect();

    if branches.is_empty() {
        return "SELECT NULL::VARCHAR AS bucket, NULL::VARCHAR AS key WHERE false".to_string();
    }
    format!(
        "SELECT * FROM ({}) ORDER BY bucket, key LIMIT {limit}",
        branches.join(" UNION ALL ")
    )
}

/// A SQL string literal.
pub(crate) fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// The spike's self-test checks, over plain DuckDB tables with the inventory's columns.
#[cfg(test)]
mod tests {
    use duckdb::Connection;

    use super::*;

    /// Rows per synthetic table: three versions per key.
    const ROWS: u64 = 3_000;
    const KEYS: u64 = ROWS / 3;
    /// The latest version of every tenth key is a delete marker.
    const CURRENT: usize = (KEYS - KEYS.div_ceil(10)) as usize;
    const LIMIT: u32 = 100;
    /// Key 1 is live. Its versions are v0, v1 and v2, with sizes 10, 11 and 12.
    const LIVE_KEY: &str = "pipeline/development/analysis/wf01/run000000/file00000001.bam";
    /// Key 0's latest version is a delete marker.
    const DELETED_KEY: &str = "pipeline/development/analysis/wf00/run000000/file00000000.bam";

    /// Two synthetic inventory tables in an in-memory database.
    fn synthetic() -> (Connection, Vec<Table>) {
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
            conn.execute_batch(&synthetic_table(table)).unwrap();
        }
        (conn, tables)
    }

    /// Three versions per key, and every version of a key has a different size.
    fn synthetic_table(table: &Table) -> String {
        format!(
            "CREATE TABLE {sql} AS \
             SELECT {bucket} AS bucket, \
                    printf('pipeline/development/analysis/wf%02d/run%06d/file%08d.bam', k % 7, k // 100, k) AS key, \
                    printf('%020d', i) AS sequence_number, \
                    printf('v%d', i % 3) AS version_id, \
                    (i % 3 = 2 AND k % 10 = 0) AS is_delete_marker, \
                    k * 10 + i % 3 AS size, \
                    TIMESTAMP '2026-01-01' + to_seconds(i) AS last_modified_date, \
                    md5(i::VARCHAR) AS e_tag, \
                    CASE k % 20 WHEN 0 THEN 'GLACIER' WHEN 1 THEN 'DEEP_ARCHIVE' \
                                WHEN 2 THEN 'INTELLIGENT_TIERING' ELSE 'STANDARD' END AS storage_class, \
                    'CRC64NVME' AS checksum_algorithm \
             FROM (SELECT i, i // 3 AS k FROM range({ROWS}) AS t(i))",
            sql = table.sql,
            bucket = literal(&table.bucket),
        )
    }

    fn fetch_page(conn: &Connection, sql: &str) -> Vec<Cursor> {
        let mut statement = conn.prepare(sql).unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn count(conn: &Connection, sql: &str) -> usize {
        conn.query_row(sql, [], |row| row.get::<_, i64>(0))
            .unwrap()
            .try_into()
            .unwrap()
    }

    #[test]
    fn current_objects_skip_delete_markers() {
        let (conn, tables) = synthetic();
        let current = count(
            &conn,
            &format!(
                "SELECT count(*) FROM ({})",
                current_sql(&tables[0].sql, "TRUE")
            ),
        );
        // arg_max finds each key's latest row another way.
        let by_arg_max = count(
            &conn,
            &format!(
                "SELECT count(*) FROM (SELECT arg_max(is_delete_marker, sequence_number) AS deleted \
                 FROM {} GROUP BY key) WHERE NOT deleted",
                tables[0].sql
            ),
        );

        assert_eq!(current, CURRENT);
        assert_eq!(by_arg_max, CURRENT);
    }

    #[test]
    fn exact_key_returns_latest_version() {
        let (conn, tables) = synthetic();
        let version: String = conn
            .query_row(
                &format!(
                    "SELECT version_id FROM ({})",
                    current_sql(&tables[0].sql, &format!("key = {}", literal(LIVE_KEY)))
                ),
                [],
                |row| row.get(0),
            )
            .unwrap();

        assert_eq!(version, "v2");
    }

    #[test]
    fn attribute_filters_apply_to_current_version_only() {
        let (conn, tables) = synthetic();
        // v0 has size 10, but the current version has size 12.
        let page = fetch_page(
            &conn,
            &page_sql(
                &tables,
                &format!("key = {}", literal(LIVE_KEY)),
                "size = 10",
                None,
                LIMIT,
            ),
        );

        assert!(page.is_empty());
    }

    #[test]
    fn deleted_key_is_not_returned() {
        let (conn, tables) = synthetic();
        let page = fetch_page(
            &conn,
            &page_sql(
                &tables,
                &format!("key = {}", literal(DELETED_KEY)),
                "TRUE",
                None,
                LIMIT,
            ),
        );

        assert!(page.is_empty());
    }

    #[test]
    fn paging_returns_every_current_object_once_in_order() {
        let (conn, tables) = synthetic();
        let mut all: Vec<Cursor> = Vec::new();
        let mut cursor = None;
        loop {
            let page = fetch_page(
                &conn,
                &page_sql(&tables, "TRUE", "TRUE", cursor.as_ref(), LIMIT),
            );
            let Some(last) = page.last().cloned() else {
                break;
            };
            all.extend(page);
            cursor = Some(last);
        }

        assert_eq!(all.len(), CURRENT * tables.len());
        assert!(all.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
