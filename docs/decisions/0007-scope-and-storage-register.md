# 7. The filemanager lists the storage locations OrcaBus knows about

- Status: Accepted
- Date: 2026-11-26

## Context

The buckets OrcaBus manages are listed in shared configuration: the bucket lists in
platform-cdk-constructs, which v1 indexes and services such as htsget and data-mover reuse, and the
bucket maps in the shared Python client. This already acts as a register, but it can only be read by
code that imports it. Otherwise, whether a location is in platform scope is checked service by
service, from access configuration.

## Decision

- To start, one filemanager covers every bucket and account OrcaBus manages, including
  research-group accounts where the platform deposits and manages data.
- The core's first use case is a central register: its Query API lists every storage location
  OrcaBus knows about, and whether each is in or out
