# 2. The core holds current state from the S3 Metadata tables

- Status: Accepted
- Date: 2026-11-26

## Context

The
[S3 Metadata tables](https://docs.aws.amazon.com/AmazonS3/latest/userguide/metadata-tables-overview.html)
provide a journal of changes, about 5 minutes behind, and a live inventory of current state, about
an hour behind. The v1 filemanager ingests S3 events into its own database and keeps past states as
well as current ones. The warehouse already keeps history.

## Decision

- The core's source is the S3 Metadata tables.
- The core holds the current state of S3 only. History is tracked by the warehouse.
- The filemanager doesn't publish an event for each ingested object, because that would replicate S3
  events.

## Consequences

- Questions about the past go to the warehouse.
- When the Query API reads the inventory table directly, the core is about an hour behind S3. That
  path stays. Alongside it, a database cache of current state, rebuilt from the tables, would make
  queries faster and can merge the journal with the inventory. Which query engine reads the tables,
  and when and on which engine to add the cache, are decided separately.
- S3 events could keep such a cache fresher than the journal.
