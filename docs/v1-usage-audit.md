# Filemanager v1 usage

This document shows all placec the deployed filemanager
([service-filemanager][OrcaBus/service-filemanager]) is used, across the
[OrcaBus](https://github.com/OrcaBus) and [umccr](https://github.com/umccr) organisations.

Code is identified by the v1 call it makes rather than by file, which can be a call to a function in
the shared Python client, or an endpoint for code that calls v1 directly. To find the code, search
the repository for the name. [v1 calls and v2](#v1-calls-and-v2) lists every call and what could
replace it.

## Summary

22 OrcaBus services call v1 at runtime, 12 pipeline managers, 6 fastq and data-movement services,
data sharing, fmannotator and UIs. The warehouse copies v1's database. Two more services depend on
v1 indirectly, and 7 repos depend on its configuration or access.

- **Where it's the right tool.**
  - It tracks the identity of read sets as they move between the cache, the archive and restored
    locations.
  - It signs long-lived download links.
  - It lets people search across buckets.
  - It gives the warehouse a single S3 source.
- **Where it isn't needed.** These uses would work without a filemanager:
  - Services wait for v1 to index files they have just written.
  - Services look up files whose location they already have.
  - Services presign files to read them, instead of having S3 read access.
  - Services find a run's outputs by `portalRunId`, although the event already gives the location
    unless the run has since been archived or moved.

Consumers generally don't need to find files they wouldn't have already known about. Most
seconds-level needs on the current filemanager v1 is a service waiting to see something that service
just wrote or moved.

| Use                                                           | Repos | Freshness needed                  | Needs a filemanager?            |
| ------------------------------------------------------------- | ----- | --------------------------------- | ------------------------------- |
| [Sync waits](#sync-waits)                                     | 6     | Seconds, self-imposed             | No                              |
| [Known-file lookups](#known-file-lookups)                     | 11    | Seconds                           | No, can use `HeadObject`        |
| [Run outputs by `portalRunId`](#run-outputs-by-portalrunid)   | 11    | Seconds to weeks                  | Only for archived or moved runs |
| [`portalRunId` labelling](#portalrunid-labelling)             | 4     | Before readers look               | No                              |
| [Read-set identity](#read-set-identity)                       | 9     | Seconds after a write or move     | Yes                             |
| [Long-lived presign](#long-lived-presign)                     | 5     | None, if signed by bucket and key | Yes                             |
| [Presign as a read credential](#presign-as-a-read-credential) | 7     | Seconds                           | No, can IAM read access         |
| [Search](#search)                                             | 2     | Minutes                           | Yes                             |
| [Warehouse replication](#warehouse-replication)               | 2     | Daily                             | Yes, as its S3 source           |
| [Configuration and access](#configuration-and-access)         | 7     | —                                 | Coupling only                   |

## Uses

The following category of use-cases has been found.

### Sync waits

Before announcing that it has finished, a service asks v1 to re-index what it just wrote and waits
until v1 reports it, so that the next service can find the files through v1.

- **icav2-wes-manager:** after every ICAv2 run, this crawls the output folder, labels it with
  `portalRunId`, and checks v1's file count against ICAv2's. It retries for up to about an hour.
- **bssh-to-aws-s3-copy-manager:** waits up to 5 minutes for v1 to index each sequencing run's
  FASTQs, so that fastq-glue can register them with fastq-manager.
- **dragen-tso500-ctdna-pipeline-manager:** waits about a minute for v1 to index its compressed
  VCFs, so that pieriandx can find them by `portalRunId`.
- **fastq-manager:** waits about a minute for v1 to index its ntsm and QC outputs before registering
  them, registering MultiQC and somalier outputs without waiting.
- **fastq-unarchiving-manager:** after restoring FASTQs, it crawls them, re-tags them with the
  original `ingestId`, then waits up to 15 minutes.
- **data-sharing-manager:** crawls the artifacts bucket before presigning files that were just
  written. If pushing FASTQs, it crawls, re-tags the copies and waits 15 minutes.

The requirement on the filemanager in these cases is mostly self-imposed, as the services wait for
files that they already have knowledge of. For example, readers can list files in S3 directly from
workflow events, know that they just moved a file, or use a stateless presigning service directly.

In this class, services call `crawl_filemanager_sync` (`POST api/v1/s3/crawl/sync`), poll
`list_files_recursively`, `list_files_from_portal_run_id` or `get_ingest_id_from_s3_uri` until the
files appear.

### Known-file lookups

A service asks v1 about a file whose bucket and key it already has.

- **Input existence checks:** 10 pipeline managers look up each input URI of a DRAFT run in v1, and
  send no READY event if one is missing.
- **icav2-data-copy-manager:** reads the size and ETag of source files, and checks the size of a
  destination it has just written. Its Lambdas and tasks have no S3 permissions, so the filemanager
  is their only view of S3.

The requirement on the filemanager is similar to the sync-wait services, except to address the need
these services would need extra S3 permissions to call `HeadObject` or similar.

In this class, the input checks call `list_files_recursively`, `get_s3_object_id_from_s3_uri`, or
`get_file_object_from_s3_uri`, which uses `GET api/v1/s3`.

### Run outputs by `portalRunId`

A service finds a run's output files through the `portalRunId` attribute, then picks files by suffix
(e.g. `_tumor.bam`, `redux.bam`).

- **Pipeline managers:** about 10 pipeline managers follow this flow.
- **icav2-wes-manager:** after each run, this service will list the run's own outputs to choose
  which to check for corruption.
- **fastq-glue:** will find a library's BAM when a DRAGEN run succeeds, based on the same event as
  fmannotator.
- **data-sharing-manager:** will list a run's outputs when packaging data, usually days or weeks
  after the run.
- **orca-ui, orca-ui-v2:** shows a run's files in the run, library and case views.

The requirement on the filemanager here can be useful as it serves as an the aggregator of a
`portalRunId`. However, some services could use the `outputUri` instead which would lead to the same
result.

Most services call `list_files_from_portal_run_id` or `get_portal_run_id_root_prefix`, which uses
`GET api/v1/s3/attributes`. Some services like the UI use `GET api/v1/s3` by
`attributes[portalRunId]` directly.

### `portalRunId` labelling

A service writes the `portalRunId` attribute onto a run's files. It is the only attribute anything
writes to v1.

- **fmannotator:** when a workflow run reaches a terminal state, labels every key matching
  `*/<portalRunId>/*`. Files that arrive afterwards are not labelled.
- **icav2-wes-manager, bssh-to-aws-s3-copy-manager, dragen-tso500-ctdna-pipeline-manager:** write
  the label themselves during their sync waits, because fmannotator would be too late for their
  readers.

The requirement is that the label has to be written before the readers above look for it. It doesn't
strictly need to depend on the filemanager because the `portalRunId` is in the file path, however
the filemanager presents a neat solution for managing it centrally. Other than a filemanager
annotation service, no other services should have to write their own `portalRunId` if this solution
is implemented.

Services currently send `PATCH api/v1/s3` with an attribute patch, through
`file_manager_patch_request`, or directly in fmannotator.

### Read-set identity

The v1 filemanager tags every object with an `ingest_id`, which if copied, carries identity. The
fastq services use it as the identity of a read set's FASTQs while they move between the cache, the
archive and restored locations.

- **fastq-manager:** Stores an `ingestId` and uses it to determine read set location.
- **fastq-glue:** registers read sets with fastq-manager after the BSSH copy.
- **fastq-unarchiving-manager:** copies archived FASTQs back, finds their original `ingestId`, and
  rewrites it onto the restored copies through v1.
- **data-sharing-manager:** resolves a FASTQ's `ingestId` to its current copy, preferring a restored
  copy over the Deep Archive original, re-tagging pushed copies.
- **fastq-decompression-manager:** keys its outputs and events by the ORA file's `ingestId`.
- **fastq-sync-manager:** checks through fastq-manager, that a read set has a copy in an active
  storage class.
- **data-mover:** makes no API calls, but its `aws s3 sync` carries the tag onto archived copies.

The requirement on the filemanager is immediate, services depend on the identity to function
correctly and wait until the filemanager catches up. Without pushing identity tracking onto these
services individually, the filemanager is required as a dependency to track moves. For
fastq-manager's own outputs, it wouldn't be needed since files could be stored as URIs without
moving. No services should have to depend on writing their own `ingestId`s with a PATCH.

Services resolve IDs with `get_ingest_id_from_s3_uri`, `get_s3_uri_from_ingest_id`,
`get_file_object_from_ingest_id` and `get_s3_objs_from_ingest_ids_map` (`GET api/v1/s3`), and re-tag
copies with `update_ingest_id` (`PATCH api/v1/s3/{id}`).

### Long-lived presign

The v1 filemanagers signs download links with a dedicated IAM user key, so they stay valid for 7
days.

- **data-sharing-manager:** puts links in external recipients' download scripts, and reuses a link
  while at least 6 days remain.
- **orca-ui, orca-ui-v2:** use links for their download, open, preview and copy-link buttons, and
  for IGV.
- **fastq-manager:** offers its own presign endpoints for read sets and MultiQC reports.
- **oncoanalyser-wgts-rna-pipeline-manager:** streams whole BAMs through samtools in ECS, which can
  take longer than a role session lasts.

There is no specific requirement on the filemanager, a stateless service can do the same using a
bucket and key.

Services call `get_presigned_url`, `get_presigned_url_from_ingest_id` or
`get_presigned_urls_from_ingest_ids` (`GET api/v1/s3/presign/{id}`, `GET api/v1/s3/presign`). The
UIs and ECS tasks call the endpoints directly.

### Presign as a read credential

A service presigns a file, then downloads it through the link, because its own role can't read it.

- **fastq-decompression-manager:** reads ORA input this way.
- **fastq-manager:** reads somalier inputs this way.
- **icav2-data-copy-manager:** reads source files this way before uploading them.
- **icav2-wes-manager:** after each run, streams outputs that look truncated, and every BAM and VCF,
  through presigned links to check they are complete.
- **bclconvert-interop-qc-pipeline-manager:** reads the MultiQC parquet file this way.
- **pieriandx-tso500-ctdna-pipeline-manager:** reads the samplesheet and sample data this way.
- **dragen-wgts-dna-pipeline-manager:** reads metrics files this way to build run tags. If a lookup
  misses, the tags are dropped.

The requirement on the filemanager could instead be solved by using `GetObject` directly with S3
read access.

Services call `get_presigned_url`, `get_presigned_url_from_ingest_id` or
`get_presigned_urls_from_ingest_ids` (`GET api/v1/s3/presign/{id}`, `GET api/v1/s3/presign`).

### Search

People search current objects across buckets, by prefix, suffix, infix, AND/OR from the browser.

- **orca-ui, orca-ui-v2:** uses search for the file browser, S3-URI and MultiQC deep links, object
  details, and the run, library and case file views, which match on `portalRunId` and key patterns.

The eventual design will center on using the warehouse as a source for this, so the requirement on
the filemanager is indirect.

The UI calls `GET api/v1/s3` with key wildcards.

### Warehouse replication

The warehouse copies the filemanager database and builds its own models on top.

- **orcahouse:** uses AWS DMS to copy the whole v1 database.
- **orcavault:** builds the warehouse models daily with dbt.

The requirement on the filemanager is by design, with a daily sync. An export might suit the design
better so that the warehouse doesn't have to depend on the filemanager database internals directly.

The warehouse makes no API calls.

### Configuration and access

These repositories make no API calls, but depend on the filemanager's configuration or access.

- **platform-cdk-constructs:** defines v1's bucket list, ingest role, presign user and domain.
- **service-htsget:** reuses v1's bucket list and ingest role.
- **service-shared-resources:** creates v1's database.
- **service-pg-dd:** dumps v1's database for manual backups.
- **frontend-infrastructure-pipelines:** sets the UIs' filemanager URL.
- **infrastructure-unimelb**: defines the data account's bucket policies, which give v1's ingest
  role and presign user access.
- **research-projects**: requires new research buckets to be visible in the filemanager.

## v1 calls and v2

This table lists every v1 call a consumer makes.

| v1 call                                                                                                                       | Endpoint                                                                           | Used for                                                                            | In v2                                                                                      |
| ----------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| `crawl_filemanager_sync`                                                                                                      | `POST api/v1/s3/crawl/sync`                                                        | Sync waits                                                                          | Pipelines can use the data they produce directly without waiting.                          |
| `list_files_recursively`, `get_file_object_from_s3_uri`, `get_s3_object_id_from_s3_uri`                                       | `GET api/v1/s3`                                                                    | Known-file lookups, the polling half of sync waits, finding an object ID to presign | Callers can check known files in S3, or optionally through a core lookup of live S3 state. |
| `list_files_from_portal_run_id`, `get_portal_run_id_root_prefix`                                                              | `GET api/v1/s3/attributes`                                                         | Run outputs by `portalRunId`                                                        | The Annotations extension, queried through the core.                                       |
| `file_manager_patch_request`                                                                                                  | `PATCH api/v1/s3`                                                                  | `portalRunId` labelling                                                             | The Annotations extension.                                                                 |
| `get_ingest_id_from_s3_uri`, `get_s3_uri_from_ingest_id`, `get_file_object_from_ingest_id`, `get_s3_objs_from_ingest_ids_map` | `GET api/v1/s3`                                                                    | Read-set identity, and passing files between steps                                  | The Identity extension.                                                                    |
| `update_ingest_id`                                                                                                            | `PATCH api/v1/s3/{id}`                                                             | Re-tagging restored and pushed copies                                               | Nothing, because identity comes from the object itself.                                    |
| `get_file_object_from_id`                                                                                                     | `GET api/v1/s3/{id}`                                                               | Resolving v1's own object ID                                                        | Not decided, could use core lookup API.                                                    |
| `get_presigned_url`, `get_presigned_url_from_ingest_id`, `get_presigned_urls_from_ingest_ids`                                 | `GET api/v1/s3/presign/{id}`, `GET api/v1/s3/presign`                              | Long-lived presign, presign as a read credential                                    | The Presign extension, which signs by bucket and key.                                      |
| none (the UIs)                                                                                                                | `GET api/v1/s3`                                                                    | Search, and the UIs' run, library and case file views                               | The core Query API, or the warehouse, which is expected to serve most lookups.             |
| none (the warehouse)                                                                                                          | v1's database                                                                      | Warehouse replication                                                               | The core's feed to the warehouse.                                                          |
| none (configuration)                                                                                                          | `FILE_MANAGER_*` shared configuration, `VITE_FILE_URL`, the `filemanager` database | Configuration and access                                                            | The bucket lists become the central register of storage locations.                         |

## Repositories

This section lists each repository's uses and the v1 calls behind them.

### Pipelines

| Repository                                                                                                 | Uses                                                                                            | v1 calls                                                                                                                                                                                                                             |
| ---------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [service-icav2-wes-manager][OrcaBus/service-icav2-wes-manager]                                             | Sync waits, `portalRunId` labelling, Run outputs by `portalRunId`, Presign as a read credential | `crawl_filemanager_sync`, `list_files_from_portal_run_id`, `file_manager_patch_request`, `get_file_object_from_ingest_id`, `get_s3_uri_from_ingest_id`, `get_presigned_url_from_ingest_id`, `GET api/v1/s3`, `GET api/v1/s3/presign` |
| [service-dragen-tso500-ctdna-pipeline-manager][OrcaBus/service-dragen-tso500-ctdna-pipeline-manager]       | Sync waits, `portalRunId` labelling, Known-file lookups                                         | `crawl_filemanager_sync`, `list_files_from_portal_run_id`, `file_manager_patch_request`, `list_files_recursively`, `get_s3_object_id_from_s3_uri`                                                                                    |
| [service-pieriandx-tso500-ctdna-pipeline-manager][OrcaBus/service-pieriandx-tso500-ctdna-pipeline-manager] | Run outputs by `portalRunId`, Presign as a read credential                                      | `list_files_from_portal_run_id`, `get_s3_object_id_from_s3_uri`, `get_presigned_url`                                                                                                                                                 |
| [service-dragen-wgts-dna-pipeline-manager][OrcaBus/service-dragen-wgts-dna-pipeline-manager]               | Known-file lookups, Presign as a read credential                                                | `list_files_recursively`, `get_s3_object_id_from_s3_uri`, `get_file_object_from_s3_uri`, `get_presigned_url`                                                                                                                         |
| [service-dragen-wgts-rna-pipeline-manager][OrcaBus/service-dragen-wgts-rna-pipeline-manager]               | Known-file lookups                                                                              | `list_files_recursively`, `get_s3_object_id_from_s3_uri`                                                                                                                                                                             |
| [service-oncoanalyser-wgts-dna-pipeline-manager][OrcaBus/service-oncoanalyser-wgts-dna-pipeline-manager]   | Known-file lookups, Run outputs by `portalRunId`, Read-set identity                             | `list_files_recursively`, `get_s3_object_id_from_s3_uri`, `GET api/v1/s3/attributes`, `get_ingest_id_from_s3_uri`                                                                                                                    |
| [service-oncoanalyser-wgts-rna-pipeline-manager][OrcaBus/service-oncoanalyser-wgts-rna-pipeline-manager]   | Known-file lookups, Read-set identity, Long-lived presign                                       | `list_files_recursively`, `get_s3_object_id_from_s3_uri`, `GET api/v1/s3`, `GET api/v1/s3/presign/{id}`                                                                                                                              |
| [service-oncoanalyser-wgts-both-pipeline-manager][OrcaBus/service-oncoanalyser-wgts-both-pipeline-manager] | Known-file lookups, Run outputs by `portalRunId`                                                | `list_files_recursively`, `get_s3_object_id_from_s3_uri`, `list_files_from_portal_run_id`, `get_portal_run_id_root_prefix`                                                                                                           |
| [service-sash-pipeline-manager][OrcaBus/service-sash-pipeline-manager]                                     | Known-file lookups, Run outputs by `portalRunId`                                                | `list_files_recursively`, `get_s3_object_id_from_s3_uri`, `GET api/v1/s3/attributes`                                                                                                                                                 |
| [service-rnasum-pipeline-manager][OrcaBus/service-rnasum-pipeline-manager]                                 | Known-file lookups, Run outputs by `portalRunId`                                                | `list_files_recursively`, `get_s3_object_id_from_s3_uri`, `list_files_from_portal_run_id`, `get_portal_run_id_root_prefix`                                                                                                           |
| [service-arriba-wgts-rna-pipeline-manager][OrcaBus/service-arriba-wgts-rna-pipeline-manager]               | Known-file lookups, Run outputs by `portalRunId`                                                | `list_files_recursively`, `get_s3_object_id_from_s3_uri`, `list_files_from_portal_run_id`, `get_portal_run_id_root_prefix`                                                                                                           |
| [service-bclconvert-interop-qc-pipeline-manager][OrcaBus/service-bclconvert-interop-qc-pipeline-manager]   | Known-file lookups, Presign as a read credential                                                | `list_files_recursively`, `get_s3_object_id_from_s3_uri`, `GET api/v1/s3`, `GET api/v1/s3/presign/{id}`                                                                                                                              |

### Fastq and data movement

| Repository                                                                         | Uses                                                                            | v1 calls                                                                                                                                                                                                                                                            |
| ---------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [service-bssh-to-aws-s3-copy-manager][OrcaBus/service-bssh-to-aws-s3-copy-manager] | Sync waits, `portalRunId` labelling                                             | `crawl_filemanager_sync`, `list_files_recursively`, `file_manager_patch_request`                                                                                                                                                                                    |
| [service-fastq-manager][OrcaBus/service-fastq-manager]                             | Read-set identity, Sync waits, Long-lived presign, Presign as a read credential | `get_ingest_id_from_s3_uri`, `get_s3_uri_from_ingest_id`, `get_s3_objs_from_ingest_ids_map`, `crawl_filemanager_sync`, `get_presigned_url`, `get_presigned_url_from_ingest_id`, `get_presigned_urls_from_ingest_ids`, `GET api/v1/s3`, `GET api/v1/s3/presign/{id}` |
| [service-fastq-glue][OrcaBus/service-fastq-glue]                                   | Read-set identity, Run outputs by `portalRunId`                                 | `list_files_from_portal_run_id`. Read sets go through fastq-manager.                                                                                                                                                                                                |
| [service-fastq-unarchiving-manager][OrcaBus/service-fastq-unarchiving-manager]     | Read-set identity, Sync waits                                                   | `crawl_filemanager_sync`, `get_file_object_from_s3_uri`, `update_ingest_id`                                                                                                                                                                                         |
| [service-fastq-decompression-manager][OrcaBus/service-fastq-decompression-manager] | Read-set identity, Presign as a read credential                                 | `GET api/v1/s3`, `GET api/v1/s3/presign/{id}`                                                                                                                                                                                                                       |
| [service-icav2-data-copy-manager][OrcaBus/service-icav2-data-copy-manager]         | Known-file lookups, Presign as a read credential                                | `get_file_object_from_s3_uri`, `get_s3_object_id_from_s3_uri`, `get_presigned_url`, `GET api/v1/s3`, `GET api/v1/s3/presign/{id}`                                                                                                                                   |
| [service-fastq-sync-manager][OrcaBus/service-fastq-sync-manager]                   | Read-set identity (through fastq-manager)                                       | None. It goes through fastq-manager.                                                                                                                                                                                                                                |
| [service-data-mover][OrcaBus/service-data-mover]                                   | Read-set identity (carries the tag)                                             | None. Its `aws s3 sync` copies the tag.                                                                                                                                                                                                                             |

### Data sharing, annotation and UI

| Repository                                                           | Uses                                                                            | v1 calls                                                                                                                                                                                                                                                                                                |
| -------------------------------------------------------------------- | ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [service-data-sharing-manager][OrcaBus/service-data-sharing-manager] | Read-set identity, Run outputs by `portalRunId`, Long-lived presign, Sync waits | `list_files_from_portal_run_id`, `get_file_object_from_id`, `get_file_object_from_ingest_id`, `get_s3_objs_from_ingest_ids_map`, `get_file_object_from_s3_uri`, `update_ingest_id`, `crawl_filemanager_sync`, `get_s3_object_id_from_s3_uri`, `get_presigned_url`, `get_presigned_urls_from_ingest_ids` |
| [service-fmannotator][OrcaBus/service-fmannotator]                   | `portalRunId` labelling                                                         | `PATCH api/v1/s3`                                                                                                                                                                                                                                                                                       |
| [orca-ui][OrcaBus/orca-ui]                                           | Search, Run outputs by `portalRunId`, Long-lived presign                        | `GET api/v1/s3`, `GET api/v1/s3/presign/{id}`, `GET api/v1/s3/presign`                                                                                                                                                                                                                                  |
| [orca-ui-v2][OrcaBus/orca-ui-v2]                                     | Search, Run outputs by `portalRunId`, Long-lived presign                        | `GET api/v1/s3`, `GET api/v1/s3/presign/{id}`, `GET api/v1/s3/presign`                                                                                                                                                                                                                                  |

### Warehouse and configuration

| Repository                                                                   | Uses                     | Depends on                                                                                                                                   |
| ---------------------------------------------------------------------------- | ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------- |
| [orcahouse][umccr/orcahouse]                                                 | Warehouse replication    | v1's database, through AWS DMS                                                                                                               |
| [orcavault][umccr/orcavault]                                                 | Warehouse replication    | v1's `s3_object` table, as replicated by orcahouse                                                                                           |
| [platform-cdk-constructs][OrcaBus/platform-cdk-constructs]                   | Configuration and access | Defines `FILE_MANAGER_BUCKETS`, `FILE_MANAGER_INGEST_ROLE`, `FILE_MANAGER_PRESIGN_USER`, `FILE_MANAGER_DOMAIN_PREFIX`, and the Python client |
| [service-htsget][OrcaBus/service-htsget]                                     | Configuration and access | `FILE_MANAGER_BUCKETS`, `FILE_MANAGER_INGEST_ROLE`                                                                                           |
| [service-shared-resources][OrcaBus/service-shared-resources]                 | Configuration and access | the `filemanager` database                                                                                                                   |
| [service-pg-dd][OrcaBus/service-pg-dd]                                       | Configuration and access | `PG_DD_DATABASE_FILEMANAGER`                                                                                                                 |
| [frontend-infrastructure-pipelines][umccr/frontend-infrastructure-pipelines] | Configuration and access | `VITE_FILE_URL`                                                                                                                              |
| umccr/infrastructure-unimelb (private)                                       | Configuration and access | v1's ingest role and presign user                                                                                                            |
| umccr/research-projects (private)                                            | Configuration and access | v1 indexing and presigning research buckets                                                                                                  |

[OrcaBus/service-filemanager]: https://github.com/OrcaBus/service-filemanager
[OrcaBus/service-icav2-wes-manager]: https://github.com/OrcaBus/service-icav2-wes-manager
[OrcaBus/service-dragen-tso500-ctdna-pipeline-manager]:
  https://github.com/OrcaBus/service-dragen-tso500-ctdna-pipeline-manager
[OrcaBus/service-pieriandx-tso500-ctdna-pipeline-manager]:
  https://github.com/OrcaBus/service-pieriandx-tso500-ctdna-pipeline-manager
[OrcaBus/service-dragen-wgts-dna-pipeline-manager]:
  https://github.com/OrcaBus/service-dragen-wgts-dna-pipeline-manager
[OrcaBus/service-dragen-wgts-rna-pipeline-manager]:
  https://github.com/OrcaBus/service-dragen-wgts-rna-pipeline-manager
[OrcaBus/service-oncoanalyser-wgts-dna-pipeline-manager]:
  https://github.com/OrcaBus/service-oncoanalyser-wgts-dna-pipeline-manager
[OrcaBus/service-oncoanalyser-wgts-rna-pipeline-manager]:
  https://github.com/OrcaBus/service-oncoanalyser-wgts-rna-pipeline-manager
[OrcaBus/service-oncoanalyser-wgts-both-pipeline-manager]:
  https://github.com/OrcaBus/service-oncoanalyser-wgts-both-pipeline-manager
[OrcaBus/service-sash-pipeline-manager]: https://github.com/OrcaBus/service-sash-pipeline-manager
[OrcaBus/service-rnasum-pipeline-manager]:
  https://github.com/OrcaBus/service-rnasum-pipeline-manager
[OrcaBus/service-arriba-wgts-rna-pipeline-manager]:
  https://github.com/OrcaBus/service-arriba-wgts-rna-pipeline-manager
[OrcaBus/service-bclconvert-interop-qc-pipeline-manager]:
  https://github.com/OrcaBus/service-bclconvert-interop-qc-pipeline-manager
[OrcaBus/service-bssh-to-aws-s3-copy-manager]:
  https://github.com/OrcaBus/service-bssh-to-aws-s3-copy-manager
[OrcaBus/service-fastq-manager]: https://github.com/OrcaBus/service-fastq-manager
[OrcaBus/service-fastq-glue]: https://github.com/OrcaBus/service-fastq-glue
[OrcaBus/service-fastq-unarchiving-manager]:
  https://github.com/OrcaBus/service-fastq-unarchiving-manager
[OrcaBus/service-fastq-decompression-manager]:
  https://github.com/OrcaBus/service-fastq-decompression-manager
[OrcaBus/service-icav2-data-copy-manager]:
  https://github.com/OrcaBus/service-icav2-data-copy-manager
[OrcaBus/service-fastq-sync-manager]: https://github.com/OrcaBus/service-fastq-sync-manager
[OrcaBus/service-data-mover]: https://github.com/OrcaBus/service-data-mover
[OrcaBus/service-data-sharing-manager]: https://github.com/OrcaBus/service-data-sharing-manager
[OrcaBus/service-fmannotator]: https://github.com/OrcaBus/service-fmannotator
[OrcaBus/orca-ui]: https://github.com/OrcaBus/orca-ui
[OrcaBus/orca-ui-v2]: https://github.com/OrcaBus/orca-ui-v2
[umccr/orcahouse]: https://github.com/umccr/orcahouse
[umccr/orcavault]: https://github.com/umccr/orcavault
[OrcaBus/platform-cdk-constructs]: https://github.com/OrcaBus/platform-cdk-constructs
[OrcaBus/service-htsget]: https://github.com/OrcaBus/service-htsget
[OrcaBus/service-shared-resources]: https://github.com/OrcaBus/service-shared-resources
[OrcaBus/service-pg-dd]: https://github.com/OrcaBus/service-pg-dd
[umccr/frontend-infrastructure-pipelines]:
  https://github.com/umccr/frontend-infrastructure-pipelines
