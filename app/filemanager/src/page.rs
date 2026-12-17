//! Page statements where an SQL statement is represents by a `union all` on buckets.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "nothing outside the tests builds pages yet")
)]

/// A bucket and the SQL that has an inventory table.
pub(crate) struct Table {
    pub(crate) bucket: String,
    pub(crate) sql: String,
}

/// The last row of the previous page.
pub(crate) type Cursor = (String, String);

/// The current objects in a table that match `key_filter`.
pub(crate) fn current_sql(table: &str, key_filter: &str) -> String {
    format!(
        "select * from (\
           select bucket, key, version_id, size, last_modified_date, e_tag, storage_class, \
                  checksum_algorithm, is_delete_marker \
           from {table} where {key_filter} \
           qualify row_number() over (partition by key order by sequence_number desc) = 1\
         ) where not coalesce(is_delete_marker, false)"
    )
}

/// A page as a statement with attribute filters run after version choice.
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
                    format!("({key_filter}) and key > {}", literal(key))
                }
                _ => key_filter.to_string(),
            };
            format!(
                "(select * from ({}) where {attribute_filter} order by key limit {limit})",
                current_sql(&table.sql, &filter)
            )
        })
        .collect();

    if branches.is_empty() {
        return "select null::varchar as bucket, null::varchar as key where false".to_string();
    }
    format!(
        "select * from ({}) order by bucket, key limit {limit}",
        branches.join(" union all ")
    )
}

/// An SQL string literal.
pub(crate) fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use duckdb::Connection;

    use super::*;

    const ROWS: u64 = 3_000;
    const KEYS: u64 = ROWS / 3;
    const CURRENT: usize = (KEYS - KEYS.div_ceil(10)) as usize;
    const LIMIT: u32 = 100;
    const LIVE_KEY: &str = "pipeline/development/analysis/wf01/run000000/file00000001.bam";
    const DELETED_KEY: &str = "pipeline/development/analysis/wf00/run000000/file00000000.bam";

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

    fn synthetic_table(table: &Table) -> String {
        format!(
            "create table {sql} as \
             select {bucket} as bucket, \
                    printf('pipeline/development/analysis/wf%02d/run%06d/file%08d.bam', k % 7, k // 100, k) as key, \
                    printf('%020d', i) as sequence_number, \
                    printf('v%d', i % 3) as version_id, \
                    (i % 3 = 2 and k % 10 = 0) as is_delete_marker, \
                    k * 10 + i % 3 as size, \
                    timestamp '2026-01-01' + to_seconds(i) as last_modified_date, \
                    md5(i::varchar) as e_tag, \
                    case k % 20 when 0 then 'GLACIER' when 1 then 'DEEP_ARCHIVE' \
                                when 2 then 'INTELLIGENT_TIERING' else 'STANDARD' end as storage_class, \
                    'CRC64NVME' as checksum_algorithm \
             from (select i, i // 3 as k from range({ROWS}) as t(i))",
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
                "select count(*) from ({})",
                current_sql(&tables[0].sql, "true")
            ),
        );
        // arg_max finds each key's latest row another way.
        let by_arg_max = count(
            &conn,
            &format!(
                "select count(*) from (select arg_max(is_delete_marker, sequence_number) as deleted \
                 from {} group by key) where not deleted",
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
                    "select version_id from ({})",
                    current_sql(&tables[0].sql, &format!("key = {}", literal(LIVE_KEY)))
                ),
                [],
                |row| row.get(0),
            )
            .unwrap();

        assert_eq!(version, "v2");
    }

    #[test]
    fn attribute_filters_apply_to_current_version() {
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
    fn deleted_key_not_returned() {
        let (conn, tables) = synthetic();
        let page = fetch_page(
            &conn,
            &page_sql(
                &tables,
                &format!("key = {}", literal(DELETED_KEY)),
                "true",
                None,
                LIMIT,
            ),
        );

        assert!(page.is_empty());
    }

    #[test]
    fn paging_returns_every_current_object() {
        let (conn, tables) = synthetic();
        let mut all: Vec<Cursor> = Vec::new();
        let mut cursor = None;
        loop {
            let page = fetch_page(
                &conn,
                &page_sql(&tables, "true", "true", cursor.as_ref(), LIMIT),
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
