# 3. The S3 Metadata tables

- Status: Accepted
- Date: 2026-11-26

## Context

The
[S3 Metadata tables](https://docs.aws.amazon.com/AmazonS3/latest/userguide/metadata-tables-overview.html)
provide a journal of changes, about 5 minutes behind, and a live inventory of current state, about
an hour behind. S3 events could be added to supplement this in a rebuildable cache database. This
would serve two purposes, which is querying directly with Athena may be too slow, and merging
multiple data sources with the inventory needs a database to track the differences. The proposal is
to start without a database.

## Decision

- The core tracks the S3 Metadata tables with an optional database cache of current state, which can
  be rebuilt from the tables at any time.
- S3 events can be added to increase the refresh speed of the cache.
- The filemanager doesn't publish an event for each ingested object, because that would replicate S3
  events.
- The database engine must be as fast as possible.

## Consequences

- Query speed doesn't have to depend on Athena.
- Until S3 events or a database are added, the core lags S3 by 1 hour.
- The tables don't carry checksum values, so checksums need a separate lookup.
