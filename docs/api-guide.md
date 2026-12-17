# Query API guide

The Query API lists the current objects in S3, read from the buckets' S3 Metadata inventory tables.
For now it's deployed in the dev account only, at `https://file-v2.dev.umccr.org`, reading the test
buckets.

It takes the OrcaBus service token. With credentials for the dev account:

```sh
export TOKEN=$(aws secretsmanager get-secret-value --secret-id orcabus/token-service-jwt \
  --query SecretString --output text | jq -r .id_token)
export API=https://file-v2.dev.umccr.org
```

The OpenAPI document is at
[`/schema/openapi.json`](https://file-v2.dev.umccr.org/schema/openapi.json), and Swagger UI at
[`/schema/swagger-ui`](https://file-v2.dev.umccr.org/schema/swagger-ui). Neither needs the token.

## Buckets

List the buckets the API reads, with the account that owns each:

```sh
curl -s -H "Authorization: Bearer $TOKEN" "$API/api/v1/buckets" | jq
```

## Objects

`/api/v1/s3` returns pages of the current objects, ordered by bucket and then key:

```sh
curl -s -H "Authorization: Bearer $TOKEN" "$API/api/v1/s3?limit=10" | jq
```

```json
{
  "results": [
    {
      "bucket": "filemanager-test-01-042906701326-ap-southeast-2-an",
      "key": "...",
      "versionId": "...",
      "size": 14,
      "lastModified": "2026-12-15T11:05:03Z",
      "eTag": "...",
      "storageClass": "STANDARD",
      "isArchived": false,
      "checksumAlgorithm": "CRC64NVME"
    }
  ],
  "nextCursor": "WyJmaWxl..."
}
```

A page has up to `limit` results, 1000 by default and at most. Pass `nextCursor` back as `cursor`,
with the same parameters, for the next page. It's `null` on the last page:

```sh
CURSOR=$(curl -s -H "Authorization: Bearer $TOKEN" "$API/api/v1/s3?limit=10" | jq -r .nextCursor)
curl -s -G -H "Authorization: Bearer $TOKEN" "$API/api/v1/s3" \
  --data-urlencode limit=10 --data-urlencode "cursor=$CURSOR" | jq
```

### Filters

`key` takes a glob: `*` matches any characters, including `/`, and `?` matches exactly one. `\`
escapes them. Matching is case-sensitive. `-G --data-urlencode` encodes the values:

```sh
# Every object under a prefix in one bucket.
curl -s -G -H "Authorization: Bearer $TOKEN" "$API/api/v1/s3" \
  --data-urlencode bucket=filemanager-test-05-042906701326-ap-southeast-2-an \
  --data-urlencode 'key=edge-cases/classes/*' | jq

# BAM files in any bucket.
curl -s -G -H "Authorization: Bearer $TOKEN" "$API/api/v1/s3" \
  --data-urlencode 'key=*.bam' --data-urlencode limit=5 | jq

# Archived objects that need restoring before they can be read.
curl -s -G -H "Authorization: Bearer $TOKEN" "$API/api/v1/s3" \
  --data-urlencode storageClass=GLACIER --data-urlencode storageClass=DEEP_ARCHIVE | jq

# Large objects modified this year.
curl -s -G -H "Authorization: Bearer $TOKEN" "$API/api/v1/s3" \
  --data-urlencode minSize=1000000 --data-urlencode modifiedAfter=2026-01-01T00:00:00Z | jq
```

`bucket` and `storageClass` can be repeated. `minSize` and `maxSize` are inclusive, in bytes.
`modifiedAfter` is inclusive and `modifiedBefore` exclusive, in RFC 3339.

## Errors

Errors are JSON with a `message`:

- 400: the parameters are invalid, for example an unknown parameter or bucket.
- 502: reading a bucket's table failed. The message names the bucket when it can.
- 504: the query took longer than 25 s. The slowest are key patterns that start with `*`, which read
  every key in every bucket, so narrow them with a prefix or `bucket`.
