# 5. Annotations are owned centrally

- Status: Accepted
- Date: 2026-11-26

## Context

The proposal was to take `portalRunId` out of the filemanager and leave the workflow manager to say
which files belong to a run. But a run's `outputUri` goes stale once its data is archived or moved,
data restored from archive isn't in the workflow manager, and services that populate drafts find
previous outputs through the filemanager today. Services would also disagree on IDs such as library
ID, which argues for one owner.

## Decision

The filemanager owns annotations centrally, starting with `portalRunId`. Annotations are written as
S3 annotations and flow back through the inventory into the Query API and the warehouse. Only stable
IDs, such as the portal run ID and library ID, are annotated. Pipelines still use the event's
`outputUri` for da
