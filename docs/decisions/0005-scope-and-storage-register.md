# 5. The filemanager lists the storage locations OrcaBus knows about

- Status: Accepted
- Date: 2026-11-26

## Context

The buckets OrcaBus manages are listed in shared configuration, with bucket lists in
platform-cdk-constructs. The v1 filemanager indexes these, and services reuse the definitions. This already acts as a
register, but it can only be read by code that imports it. Otherwise, whether a location is in platform scope is
checked service by service.

## Decision

- The core's Query API lists every storage location OrcaBus knows about.
- Enforcing external sharing or access policy, or mechanisms such as TREs, are out of scope.

## Consequences

- Services and people ask the filemanager which buckets OrcaBus manages, instead of reading the
  shared configuration or their own access setup.
- Whether any signed-in caller can list every bucket is still open.
- Where user access is handled within the platform is an open question.

