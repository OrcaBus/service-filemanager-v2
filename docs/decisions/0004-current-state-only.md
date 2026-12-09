# 4. Current state only

- Status: Accepted
- Date: 2026-11-26

## Context

The v2 filemanager will track current state only, unlike the v1. The warehouse already keeps history
which solves the history use-case.

## Decision

The filemanager holds the current state of S3 only.

## Consequences

- Questions about the past go to the warehouse.
- The core's store can be rebuilt from S3 at any time ([0003](0003-s3-metadata-tables.md)).
