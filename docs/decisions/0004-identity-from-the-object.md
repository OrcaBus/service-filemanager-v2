# 4. Identity comes from the object

- Status: Proposed
- Date: 2026-11-26

## Context

The v1 filemanager tags every object with an `ingest_id` after upload. The fastq services use it to
follow read sets as they move, and services re-tag copies that have lost it (see
[v1 usage](../v1-usage-audit.md#read-set-identity)).

## Decision

A file's identity comes from the object itself, not from a tag written after upload. The v2
filemanager's data model includes the full-object checksum. Finding copies of a file is the Identity
extension's job.

## Consequences

- Copies don't need re-tagging.
- The S3 Metadata tables don't carry checksum values and S3 events carry only ETags, so checksums
  need a separate lookup or a tagging step.
- How the checksum and path are combined, and whether the ETag is a fallback, is left to the
  Identity extension.
- Whether this is sufficient for move tracking or if another mechanism is needed is still undecided.
