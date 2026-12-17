# filemanager-api

Runs the Query API as a local server, or as a Lambda function.

## Running locally

It reads the S3 Metadata tables directly, so it needs credentials for a role that can read them. In
BETA, any role named `orcabus-file-manager-v2-*` can read the dev buckets' tables (ADR 0006). From
`app/`:

```sh
export AWS_PROFILE=<a profile for an orcabus-file-manager-v2-* role in BETA>
export FILEMANAGER_BUCKETS='[
  {"bucket": "<bucket>", "account": "<the account that owns it>"},
  {"bucket": "<another bucket>", "account": "<its account>", "archiveTiers": true}
]'
cargo run --release -p filemanager-api -- --auto-install
```

- `--release` compiles DuckDB with optimisations. A debug build of DuckDB is much slower.
- `--auto-install` lets DuckDB download its `aws`, `httpfs` and `iceberg` extensions into
  `~/.duckdb/extensions` the first time. Deployments package them instead.
- `archiveTiers` is optional. Set it for buckets that use Intelligent-Tiering's archive tiers, so
  `isArchived` is `null` for their Intelligent-Tiering objects.

Then query it:

```sh
curl 'http://127.0.0.1:8000/api/v1/s3?limit=10'
curl 'http://127.0.0.1:8000/api/v1/s3?bucket=<bucket>&key=<prefix>/*'
curl 'http://127.0.0.1:8000/api/v1/s3?key=*/<id>/*&storageClass=GLACIER&minSize=1000000'
```

Send `+` as `%2B` and `\` as `%5C` in parameters. Swagger UI is at
<http://127.0.0.1:8000/schema/swagger-ui>, and the OpenAPI document at `/schema/openapi.json`.

`--help` lists every option and its environment variable. `RUST_LOG` sets the log level, for example
`RUST_LOG=debug`.

## Running as a Lambda function

When Lambda starts it, with `AWS_LAMBDA_RUNTIME_API` set, it answers API Gateway HTTP API events
(payload version 2) instead of listening on an address. It takes the same `FILEMANAGER_*`
environment variables, except that:

- `FILEMANAGER_MEMORY_LIMIT` defaults to 75% of the function's memory.
- `FILEMANAGER_AUTO_INSTALL` isn't allowed, so the extensions must be packaged with the function, in
  `FILEMANAGER_EXTENSION_DIRECTORY`.

## Checking the tables

The `filemanager` crate has tests against real tables, ignored by default. With the same
credentials, from `app/`:

```sh
FILEMANAGER_TEST_BUCKETS="$FILEMANAGER_BUCKETS" \
  cargo test --release -p filemanager integration -- --ignored --nocapture
```

They check the inventory tables' columns and types, and read a page from each bucket. They also
print how long prefix and infix pages take with bound values and with literals, and both query
plans.
