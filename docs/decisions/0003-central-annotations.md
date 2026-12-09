# 3. Annotations are owned centrally

- Status: Accepted
- Date: 2026-11-26

## Context

It may be possible to take the `portalRunId` out of the filemanager and leave the workflow manager
to say which files belong to a run. But a run's `outputUri` could go stale once its data is archived
or moved, data restored from archive isn't in the workflow manager, and services that populate
drafts currently find previous outputs through the filemanager. Services could also disagree on IDs
such as library ID, which means a central owner might be the best choice.

## Decision

The filemanager owns annotations centrally, starting with `portalRunId`, and extending to other
stable IDs.

## Consequences

- Pipelines can still use the event's `outputUri` for data they have just produced.
- A run's files can be found after they are archived or moved.
- Fast-changing business logic stays downstream, where the warehouse can rerun it.
- Objects can arrive before their annotations, so the warehouse links them later.
- How annotations are stored is left to the Annotations extension.
