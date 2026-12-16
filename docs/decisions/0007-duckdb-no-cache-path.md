# 7. The no-cache path queries the inventory tables with DuckDB

- Status: Accepted
- Date: 2026-12-16

## Context

The Query API's no-cache path reads the inventory tables on every request
([0002](0002-s3-metadata-tables.md)) and across accounts
([0006](0006-terraform-table-bucket-policies.md)). With pages needing the latest version of each key
from every bucket's table, and a wildcard in the middle of a key scanning every table, a suitable
engine is required.

The options were Athena, DuckDB and DataFusion. Athena submits and polls each query, costing seconds
for a single key. It also needs a Glue catalog integration, complicating setup. DataFusion is more
low-level and pre-1.0. DuckDB has fewer of these issues, as long as it's fast enough. A test over 2
million synthetic rows across accounts, on compute sized like the largest Lambda, answered every
page in under 0.8 s.

## Decision

The no-cache path runs DuckDB inside the Query API's process. It attaches each owner account's
`aws-s3` table bucket through the S3 Tables Iceberg endpoint.

## Consequences

- SQL does the key matching, version selection and paging, so the core has little query code. The
  only access it needs is read access to the tables: no Athena workgroup, results bucket, Glue
  catalog or Lake Formation.
- DuckDB's Iceberg support is young and has had wrong-result bugs, so it needs a pinned version and
  tests of the query semantics.
- DuckDB is slow to compile, and its extensions must be downloaded when packaging or at runtime.
- DataFusion with iceberg-rust remains the fallback.
