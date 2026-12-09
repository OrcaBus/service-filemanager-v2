# 2. A core service plus separately deployed extensions

- Status: Accepted
- Date: 2026-11-26

## Context

v1 indexes S3, serves queries, presigns, tags objects with an `ingest_id`, stores attributes and
feeds the warehouse, all in one service. Most consumers use only a part of it.

## Decision

v2 is a small core service plus extensions, each possibly having its own repository and deployment.
The core ingests S3 metadata, holds current state, serves a Query API and feeds the warehouse. The
initial extensions that serve use-cases are presigning, identity, annotations, and lifecycle
management, with other extensions possible later.

## Consequences

- The core stays lean and fast. For orchestation, query speed matters most.
- Each extension can be built, deployed and retired on its own.
- There are more repositories and deployments to run, and the Query API becomes a contract between
  them.
