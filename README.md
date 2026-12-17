# filemanager v2

The version 2 of filemanager will be a more targetted service that answers what objects exist in S3,
and where. Extensions will be added as separate services, and S3 will be the source of truth.

This re-design means that dependent consumers will be able to use the filemanager more effectively
where it makes sense, and the purpose of it's use is part of the scope, and remove uses where it's
not needed or blocks current consumers unnecessarily.

This is a redesign of [service-filemanager] (v1). v1 keeps running while its consumers move across
gradually.

![Filemanager architecture](docs/diagrams/filemanager-architecture.drawio.svg)

## In scope

**Core**

- Ingests the [S3 Metadata tables]: the journal (changes, about 5 minutes behind) and the live
  inventory (current state, about an hour behind).
- Holds the **current state of S3 only**. History stays with the warehouse ([orcahouse]).
- Serves a small Query API: search, list, and filter across buckets and accounts, without the caller
  needing S3 permissions.
- Answers queries straight from the inventory table. It will also keep a database cache of current
  state, rebuildable from S3 at any time, as a second, faster path.
- Feeds the warehouse.

**Extensions**, each has its own deployment and talks to S3 and the core's Query API:

| Extension   | Job                                                                   |
| ----------- | --------------------------------------------------------------------- |
| Presign     | Long-lived download links for people, the UI and external recipients. |
| Annotations | Typed labels on objects, e.g. the portal run ID.                      |
| Identity    | Identifies files and can serve as the basis for move tracking.        |
| Lifecycle   | Archives, restores and moves data on request.                         |

## Out of scope

- Keeping history, which is the warehouse's role.
- Generally we should avoid having it sit in a pipeline's critical path. Pipelines use the data they
  produce directly, and don't have to wait for the filemanager to see it.
- Enforce external data-sharing or access policy, or provide external sharing mechanisms.

## Documentation

| Document                                    | What it is                                                                                                      |
| ------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| [decisions/](docs/decisions/README.md)      | Architecture decision records.                                                                                  |
| [api-guide.md](docs/api-guide.md)           | Examples of querying the deployed API.                                                                          |
| [v1-usage-audit.md](docs/v1-usage-audit.md) | Where v1 is used today.                                                                                         |
| [diagrams/](docs/diagrams)                  | [`filemanager-architecture.drawio.svg`](docs/diagrams/filemanager-architecture.drawio.svg) is the architecture. |

## Development

Checks and formatting run as [pre-commit](https://pre-commit.com/) hooks.

The core is a Rust workspace in [app/](app/README.md). Its deployment is TypeScript CDK in `bin/`
and `infrastructure/`. Run `make install-all` once, then `make check-all` and `make test-all` run
what CI runs.

[service-filemanager]: https://github.com/OrcaBus/service-filemanager
[orcahouse]: https://github.com/umccr/orcahouse
[S3 Metadata tables]:
  https://docs.aws.amazon.com/AmazonS3/latest/userguide/metadata-tables-overview.html
