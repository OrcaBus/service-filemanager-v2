# 1. A core service plus extensions

- Status: Accepted
- Date: 2026-11-26

## Context

The v1 filemanager indexes S3, serves queries, presigns, tags objects with an `ingest_id`, stores attributes and
feeds the warehouse, in one service. Most consumers use only a part of it.

## Decision

The v2 filemanager is a small core service plus extensions, each possibly with its own repository and deployment.
The core ingests S3 metadata, holds current state, serves a Query API and feeds the warehouse.

## Consequences

- The core stays lean and fast. For orchestration, query speed matters most.
- Each extension can be built, deployed and retired on its own.
- There are more deployments to run, and the Query API becomes a contract between them.
- The current list of possible extensions is in the [README](../../README.md).
