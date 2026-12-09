# Architecture decision records

**ADR** stands for _Architecture Decision Record_: a short note of one significant decision, why it
was made, and what it changes. Each file in this folder is one ADR.

Use [0000-template.md](0000-template.md). Accepted ADRs are not edited; supersede them with a new
one and update the old one's status to point to it.

## When to write an ADR

Write one only when the decision is hard or costly to reverse **and** someone will plausibly ask
"why?" later. If you cannot name a realistic alternative that was considered, it is probably not an
ADR.

Write an ADR for:

- The shape of the service: what is in the core and what is an extension.
- Data sources, freshness and what state is kept.
- Platform and tooling choices, such as the cache database engine.
- Cross-cutting behaviour: identity, annotations, scope and access.
- Deliberately rejected or deferred options that people will keep suggesting.

Do not write an ADR for details of one change, anything easily changed in a single PR, or naming and
style.

## How

- Copy the template, take the next number, and name the file `NNNN-short-title.md`.
- Keep it short: Context, Decision, Consequences. Link instead of repeating other docs.
- Do not invent history. If the reasoning is reconstructed, say so in the text.
- Add a row to the index below in the same change.

## Index

Status values: Proposed, Accepted, Superseded by NNNN.

| #    | Decision                                                                                              | Status   |
| ---- | ----------------------------------------------------------------------------------------------------- | -------- |
| 0001 | [Record architecture decisions](0001-record-architecture-decisions.md)                                | Accepted |
| 0002 | [A core service plus separately deployed extensions](0002-core-plus-extensions.md)                    | Accepted |
| 0003 | [The S3 Metadata tables, cached in a rebuildable database](0003-s3-metadata-tables.md)                | Accepted |
| 0004 | [Current state only; history stays in the warehouse](0004-current-state-only.md)                      | Accepted |
| 0005 | [Annotations are owned centrally](0005-central-annotations.md)                                        | Accepted |
| 0006 | [Identity comes from the object, not a tag](0006-identity-from-the-object.md)                         | Accepted |
| 0007 | [The filemanager lists the storage locations OrcaBus knows about](0007-scope-and-storage-register.md) | Accepted |
