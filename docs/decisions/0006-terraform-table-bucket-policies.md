# 6. Metadata tables are configured with Terraform and read through table bucket policies

- Status: Accepted
- Date: 2026-12-14

## Context

The core reads the S3 Metadata tables ([0002](0002-s3-metadata-tables.md)). Each bucket's tables
live in its owner's account, in the AWS-managed `aws-s3` table bucket. The indexed buckets are
spread across the data account, research accounts and the OrcaBus stage accounts, and different
tools create them.

## Decision

- Every indexed bucket has the journal and inventory tables, configured in IaC. A shared Terraform
  module in `infrastructure-unimelb` configures an account's buckets and its `aws-s3` table bucket
  policy. Other Terraform repos use the same module, and CDK stacks configure the buckets they
  create.
- Readers in other accounts get access through the owner account's `aws-s3` table bucket policy.
  Access is read-only, granted to roles by name prefix, and limited to each reader's buckets.
  Readers in the same account use IAM directly.

## Consequences

- The filemanager reads every account with one set of credentials, without assuming roles, Lake
  Formation, a Glue catalog or RAM shares.
- The stage boundary is in the policy, not the account, so dev and prod buckets in the same account
  can have different readers.
- A new filemanager role can read without a policy change. Any role with the prefix in a reader's
  account can read that reader's buckets.
- Each account has one `aws-s3` policy, so the module owns it, and other readers are added through
  the module.
- CloudFormation can set metadata configuration only on buckets its stack creates.
