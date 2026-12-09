# 6. Identity comes from the object, not a tag

- Status: Accepted
- Date: 2026-11-26

## Context

v1 tags every object with an `ingest_id` after upload. The fastq services use it to follow read sets
as they move, and services re-tag copies that lose it
([v1 usage](../v1-usage-audit.md#read-set-identity)).

## Decision

A file's identity is inherent to the object: its full-object checksum plus part of its path, such as
the portal run ID. The ETag is a fallback with known problems. The v2 data model includes the
full-object checksum, as the warehouse asked. Finding copies of a file is the Identity extension,
which is planned.

## Consequences

- No tagging after upload, and no re-tagging of copies.
- The S3 Metadata tables don't carry checksum values and S3 events carry only ETags, so checksums
  need a separate lookup.
- Whether this is sufficient for move tracking or if another mechanism is needed is still undecided.
